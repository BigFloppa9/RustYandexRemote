# Рецепт сборки

См. `knowledge/07-BUILD-TEST-DEPLOY.md` (раздел «Тулчейн в песочнице»). Коротко: micromamba (с GitHub) -> окружение rs (rust, rust-src) -> `pip install ziglang` -> обёртки `zcc-aarch64`, `zar` в /tmp -> `. env.sh` ->
`cargo build --release -p zbot -Zbuild-std=std,panic_abort --target aarch64-unknown-linux-musl`.
