# Contributing

Bug reports, ideas and pull requests are welcome. For a large change, open an issue first so we can agree on the approach.

## Set up

Follow the setup for [Windows](README.md#setup-on-windows) or [Ubuntu](README.md#setup-on-ubuntu).

## Before you open a pull request

```sh
cargo clippy --all-targets -- -D warnings
cargo test
```

Both must pass. CI runs them on Ubuntu and Windows.

## Rules

- Put system calls in `src/platform`, for both systems. If one system cannot report a value, return `None`. Never show an invented number.
- Do not block the UI thread. Slow work belongs in `src/telemetry`.
- Explain every `unsafe` block with a `SAFETY` comment.
- Tests may only stop or change processes that they started themselves.
- Use [Conventional Commits](https://www.conventionalcommits.org), such as `fix(windows): read disk names correctly`.
- Never commit keys, passwords or `.env` files.
- After a change of `Cargo.lock`, run `scripts/licenses.py` (Linux, needs Python 3) and commit what it writes. The app and its package carry the licence of every library.
- Only add what may be given away under the [MIT License](LICENSE) or a similar one. Your own work is published under the MIT License too.
