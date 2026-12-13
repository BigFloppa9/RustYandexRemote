//! Read-only device and volume diagnostic, no Telegram poller or device changes.
use stationbot_luna::Luna;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 {
        eprintln!("Usage: luna-readonly-check <loopback-api-url> <expected-model>");
        std::process::exit(2);
    }
    let result = async {
        let client = Luna::new(&args[0], &args[1], None)?;
        let device = client.device().await?;
        let volume = client.volume().await?;
        println!(
            "model={} feature_count={} volume={}",
            device.model,
            device.features.len(),
            volume
        );
        Ok::<(), stationbot_luna::Error>(())
    }
    .await;
    if let Err(error) = result {
        eprintln!("read-only check failed: {error}");
        std::process::exit(1);
    }
}
