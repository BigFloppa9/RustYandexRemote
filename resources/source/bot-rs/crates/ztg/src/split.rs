//! Обход DPI на стороне приложения: первое TLS-сообщение (ClientHello) уходит в сеть несколькими TCP-сегментами,
//! разрез делается внутри имени сервера (SNI). Так делают режимы `split` и `multisplit` в zapret: сигнатура имени
//! не лежит целиком в одном пакете, и простой DPI её не видит. Данные остаются теми же байтами, сервер собирает их обратно.
//! Это не замена raw-режимов zapret (fake, TTL, seqovl): им нужны права на сырые пакеты, а здесь обычный сокет.
use std::io;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::time::{sleep, Sleep};

/// Пауза между кусками первого сообщения: достаточно, чтобы ядро отправило их отдельными сегментами.
const GAP: Duration = Duration::from_millis(3);

pub struct SplitHello<S> {
    inner: S,
    sni: Vec<u8>,
    /// Абсолютные позиции разрезов от начала потока; пока список не пуст, идёт первое сообщение.
    cuts: Vec<usize>,
    written: usize,
    started: bool,
    gap: Option<Pin<Box<Sleep>>>,
}

impl<S> SplitHello<S> {
    pub fn new(inner: S, sni: &str) -> Self {
        SplitHello { inner, sni: sni.as_bytes().to_vec(), cuts: Vec::new(), written: 0, started: false, gap: None }
    }

    /// Места разрезов: после первого байта и посередине имени сервера (если оно найдено в сообщении).
    fn plan(&self, first: &[u8]) -> Vec<usize> {
        if first.first() != Some(&0x16) || first.len() < 6 {
            return Vec::new();
        }
        let mut cuts = vec![1];
        if let Some(p) = first.windows(self.sni.len().max(1)).position(|w| w == self.sni.as_slice()) {
            let mid = p + self.sni.len() / 2;
            if mid > 1 && mid < first.len() {
                cuts.push(mid);
            }
        }
        cuts
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for SplitHello<S> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for SplitHello<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        let this = &mut *self;
        if !this.started {
            this.started = true;
            this.cuts = this.plan(buf);
        }
        if let Some(g) = this.gap.as_mut() {
            if g.as_mut().poll(cx).is_pending() {
                return Poll::Pending;
            }
            this.gap = None;
        }
        let limit = this.cuts.first().map(|c| c - this.written).filter(|l| *l > 0);
        let part = limit.map_or(buf, |l| &buf[..l.min(buf.len())]);
        let n = match Pin::new(&mut this.inner).poll_write(cx, part) {
            Poll::Ready(Ok(n)) => n,
            other => return other,
        };
        this.written += n;
        if this.cuts.first().is_some_and(|c| *c <= this.written) {
            this.cuts.remove(0);
            this.gap = Some(Box::pin(sleep(GAP)));
        }
        Poll::Ready(Ok(n))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::AsyncWriteExt;

    /// Приёмник, который запоминает размер каждой записи.
    #[derive(Clone, Default)]
    struct Rec(Arc<Mutex<Vec<Vec<u8>>>>);

    impl AsyncWrite for Rec {
        fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
            self.0.lock().unwrap().push(buf.to_vec());
            Poll::Ready(Ok(buf.len()))
        }
        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }
        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    fn hello(sni: &str) -> Vec<u8> {
        let mut v = vec![0x16, 0x03, 0x01, 0x00, 0x30, 0x01, 0x00, 0x00, 0x2c];
        v.extend_from_slice(&[0xAA; 20]);
        v.extend_from_slice(sni.as_bytes());
        v.extend_from_slice(&[0xBB; 10]);
        v
    }

    #[tokio::test]
    async fn client_hello_is_cut_inside_the_server_name_and_bytes_are_unchanged() {
        let rec = Rec::default();
        let mut s = SplitHello::new(rec.clone(), "proksa.example.workers.dev");
        let h = hello("proksa.example.workers.dev");
        s.write_all(&h).await.unwrap();
        s.write_all(b"after hello").await.unwrap();
        let chunks = rec.0.lock().unwrap().clone();
        assert_eq!(chunks.len(), 4, "1 байт, до середины имени, остаток, затем обычные данные: {:?}", chunks.iter().map(Vec::len).collect::<Vec<_>>());
        assert_eq!(chunks[0].len(), 1);
        let p = h.windows(26).position(|w| w == b"proksa.example.workers.dev").unwrap();
        assert_eq!(chunks[0].len() + chunks[1].len(), p + 13, "разрез по середине имени");
        let joined: Vec<u8> = chunks.concat();
        assert_eq!(&joined[..h.len()], h.as_slice());
        assert_eq!(chunks[3], b"after hello", "после первого сообщения записи идут без изменений");
    }

    #[tokio::test]
    async fn non_tls_first_write_is_left_alone() {
        let rec = Rec::default();
        let mut s = SplitHello::new(rec.clone(), "x.example.com");
        s.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
        assert_eq!(rec.0.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn name_not_found_still_cuts_after_first_byte() {
        let rec = Rec::default();
        let mut s = SplitHello::new(rec.clone(), "absent.example.com");
        s.write_all(&hello("other.host")).await.unwrap();
        let sizes: Vec<usize> = rec.0.lock().unwrap().iter().map(Vec::len).collect();
        assert_eq!(sizes[0], 1);
        assert_eq!(sizes.len(), 2);
    }
}
