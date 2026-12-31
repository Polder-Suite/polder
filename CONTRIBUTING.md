# Contributing

Polder Suite is at an early stage, and much still changes. Open an issue before you start on something large, so nobody does work that does not fit.

## Before you send a change

1. Set up the project as described in the [README](README.md#get-started).
2. Keep the change small and about one thing. [AGENTS.md](AGENTS.md) has the layout of the code and the rules. They are the same for people and for coding agents.
3. Run `just check` and `just test`. Both must pass.

A change to the shared library in `crates/polder-core` or to the API affects every product. Discuss it in an issue first.

## Sign your commits off

Every commit needs a line that says you may contribute the code:

```
Signed-off-by: Your Name <you@example.com>
```

`git commit -s` adds it. With it you agree to the [Developer Certificate of Origin](https://developercertificate.org). You keep the copyright on your work, and it is shared under the licence of this project.

## Licence

The code is under the [AGPL 3.0](LICENSE).
