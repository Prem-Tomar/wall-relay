# Contributing to WallRelay

We welcome pull requests for bug fixes, features, tests and documentation on Windows and macOS. For a larger change such as a new platform backend, consider [opening an issue](https://github.com/Prem-Tomar/wall-relay/issues) first to discuss the design.

1. [Fork WallRelay](https://github.com/Prem-Tomar/wall-relay/fork) and clone your fork.
2. Create a branch from the latest `main`. Keep each commit small and focused.
3. Follow the [build instructions](README.md#build-and-launch) and run the checks relevant to your change.
4. Push your branch to your fork. [Open a pull request](https://github.com/Prem-Tomar/wall-relay/compare) with `Prem-Tomar/wall-relay` as the base repository and `main` as the base branch.

## Testing your change

For Rust changes, run these checks on the affected platforms.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
```

For display, image or interface changes, run `.\scripts\test-windows.ps1` on Windows or `./scripts/test-desktop.sh` on macOS in a graphical session. Both scripts use generated 8K wallpapers and simulated displays. Include a screenshot for visible changes and mention which checks used physical displays. Remove personal paths and private images from screenshots and logs.

If you couldn't run a check, mention it in the pull request so reviewers know what still needs testing. For documentation changes, checking the text and links is enough.

WallRelay is licensed under [GPL-3.0-only](LICENSE). Only submit code and assets you have the right to contribute under that license.
