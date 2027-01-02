# Desktop app (proof of concept)

A Tauri app that asks for the address of a Polder Suite installation and opens
its screens. It has no screens of its own besides that question.

```sh
cd desktop
cargo run      # start the app
cargo test     # test which addresses are accepted
```

app.poldersuite.com is there from the start. The rail on the left switches between the servers you added. "+" adds one, and
the small "x" that shows on hover removes one, after asking.

A server is shown with the name of the organisation you are signed in to there, and two
letters of that name. The app reads the name when a page of the open server has loaded.
The pencil that shows on hover gives a server a name of your own, on this computer only.

Not done: installers and signing, updates, a tray icon, notifications, and
opening outside links in the browser. Only tried on Windows.
