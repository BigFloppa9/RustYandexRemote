# meta developer: @RUIS_VlP, @RoKrz
# meta banner: https://raw.githubusercontent.com/Ruslan-Isaev/modules/refs/heads/main/photos/banner.jpg
# meta pic: https://kappa.lol/21nHvy
# requires: yt_dlp yt-dlp-ejs aiohttp aiofiles mutagen curl_cffi Pillow

__version__ = (3, 5, 6)

import yt_dlp

@loader.tds
class YouTube_DLDMod(loader.Module):
    """Помогает скачивать видео с YouTube, TikTok и др. SponsorBlock вырезает рекламу, -s/-e берут только отрезок."""

    __version__ = (3, 5, 6)

    strings = {
        "name": "YouTube-DLD",
        "no_link": EMOJI_WARN + " <b>Пожалуйста, укажите ссылку на видео либо ответьте на сообщение с ней.</b>",
        "bot_fallback": EMOJI_DOWNLOAD + " <b>Напрямую не вышло, пробую через @save4ch_bot...</b>",
        "uploading_head": EMOJI_ARROW + " <b>Отправляю видео.</b>",
        "downloading_head": EMOJI_DOWNLOAD + " <b>Загружаю видео.</b>",
    }
