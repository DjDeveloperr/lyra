# lyra-app

Lyra's Rune UI (binary `lyra`), written only against `lyra_core::{Catalog, Playback}`.

- `lyra` uses `lyra-apple` and `lyra-player` (`real` feature, enabled by default).
- `lyra --mock` (or building with `--no-default-features`) runs entirely on `lyra_core::mock`.
- Headless snapshot runs default to mock; pass `--real` to hit the live Apple Music catalog.

## Apple Ecosystem Hub

Launch `lyra --sign-in` or `lyra --open-account` to open the Apple Music account card
in Settings, including when Lyra normally starts in MiniPlayer mode. The real app
can prefill the Apple ID from `APPLE_ACCOUNT_EMAIL`. Authentication and verification
stay in Lyra.

On Linux, the interactive real app atomically replaces
`$XDG_STATE_HOME/lyra/ecosystem-status.json` (default
`~/.local/state/lyra/ecosystem-status.json`) after restoring the account and when
authorization changes. Mock and headless runs leave the file alone. Treat a missing
file as unknown and `updated_unix` as a Unix timestamp in seconds for the last update.

The booleans `signed_in`, `library_ready`, and `playback_ready` are independent signals.
Library expiry clears the first two even if playback remains authorized.
`storefront` is the two-letter library storefront when known. `account_hint` stays
null because restored credentials contain no verified email. The snapshot contains
no credentials or sign-in form values.

## Snapshots

Debug builds take Rune's headless flags. Scenes are listed in `src/scenes.rs` (`--list-scenes`):

```sh
lyra --snap snaps/album.png --scene album --size 1440x900 --scale 1 --settle
# mid-transition frames: replay an input script and snap partway through
lyra --scene home --script crates/lyra-app/scripts/open-album.json \
     --snap snaps/mid-open-album-0.48.png --at 0.48 --size 1440x900 --scale 1
```

`snaps/` is git-ignored. Render every scene with `scripts/snap-all.sh` and the mid-transition
frames with `scripts/mid.sh` (run from the workspace root; `LYRA_BIN` overrides the binary).
