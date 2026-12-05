# xcap 0.0.14 (copia local)

Copia de `xcap 0.0.14` (crates.io) usada via `[patch.crates-io]` no Cargo.toml da raiz.

Unica alteracao: `src/linux/wayland_capture.rs`, duas chamadas `proxy.method_call(...)?;` passam a
`let _: () = proxy.method_call(...)?;`. A partir do Rust 1.100 o tipo de retorno nao anotado cai
para `!`, que nao implementa `dbus::arg::ReadAll` (erro E0277, rust-lang/rust#148922). `()` e o
mesmo tipo que o compilador inferia antes, entao o comportamento nao muda.

Remover esta copia quando o LiteGif atualizar para uma versao do xcap que ja traga a correcao.
