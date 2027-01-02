# Desktop app (proof of concept)

A Tauri app that asks for the address of a Polder Suite installation and opens
its screens. It has no screens of its own besides that question.

```sh
cd desktop
cargo run      # start the app
cargo test     # test which addresses are accepted
```

"Server > Change server" goes back to the question.

Not done: installers and signing, updates, a tray icon, notifications, and
opening outside links in the browser. Only tried on Windows.
