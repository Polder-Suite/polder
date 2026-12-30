<img src="assets/icon.svg" width="64" height="64" alt="">

# Polder Suite

A self-hostable suite for teams that build and run software. It is in an early stage: there is nothing to use yet.

## Development

You need [Rust](https://rustup.rs), [just](https://just.systems) and Docker. On Windows you also need the Visual Studio C++ build tools with a Windows SDK.

```
just setup
just check
just test
just run
```

`just setup` writes a database URL and a port to `.env`. While `just run` is active, `/health` on that port answers with `{"status":"ok"}`.
