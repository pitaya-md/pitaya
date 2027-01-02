# Showcase

The `preview` binary can show the app by itself, for a video. It starts without an account, opens a vault
of almost 300 notes about mathematics and history, and uses it with the real pointer at the pace of a
person. At the end it scrolls the whole sidebar, goes through every note of its root with the keyboard, in
the same tab, and opens a note with the numbers.

```bash
scripts/showcase.sh                        # builds the app, measures it, and waits 10 seconds to begin
scripts/showcase.sh --app ~/Downloads/Pitaya.app --wait 20 --speed 1.2
scripts/study-vault.sh                     # only opens the vault, to try things by hand
scripts/study-vault.sh ~/Studies           # writes it into a new folder and opens it there
```

`--app` takes a downloaded test build, which needs no toolchain. An app that was released has neither
command.

- **Nothing of a person is touched.** The vault, the settings and the list of vaults are in a temporary
  folder, which goes when the app quits. Sync is offline and the keychain is left alone.
- **Esc ends it**, and so do a click, the wheel, and a move of the mouse. The app stays open.
- **The window is 1280 by 720 points**, in the middle of the screen, in every run.
- **macOS** needs no permission: the program moves the pointer and gives the clicks only to its own window.
  **Linux** needs an X11 session, as Wayland lets no program move the pointer.

## The numbers

The last note says for each number when it was measured.

- **Live:** from the key in the sidebar to the frame that has the note, in the window of the video.
  Formulas and pictures are drawn beside it and can follow the text by a moment.
- **Before the recording:** the measurement of [`app_benchmarks`](performance.md), on a copy of the same
  vault and without a window.

## Changing it

`crates/pitaya/src/bin/preview/showcase/script.rs` has the scenes, one function each. They find a button by
the name that a screen reader says, so a renamed button needs a new name there; the error lists what the
window has. The vault is in `crates/pitaya/src/bin/preview/study/`, and `{{today+3}}` in a text or a name
becomes a day. Add a new file to the list in `study.rs`. The short notes of the root are lines of
`study/topics.txt`.
