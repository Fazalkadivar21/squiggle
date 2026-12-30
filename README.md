# Squiggle

Voice typing for Linux. Tap a key, talk, tap it again, and the words are where your cursor is. Speech is recognized on
your own computer. There is no cloud and no account.

[![Watch the demo](docs/app.png)](docs/demo.mp4)

[Website](https://fazalkadivar21.github.io/squiggle/) · [Watch the 15 second demo](docs/demo.mp4)

## Using it

- **Tap Right Ctrl** to start, tap again to finish. Or hold it while you talk. **Esc** throws the recording away.
- **Dictionary**: names and jargon to listen for, and corrections for words it keeps getting wrong.
- **Snippets**: say a short phrase, get a long text.
- **History**: every dictation, searchable, each with a squiggle drawn from the loudness of your voice.

The key can be changed in Settings. `squiggle --toggle`, `--start`, `--stop` and `--cancel` do the same from a
compositor keybind.

## Installing

Squiggle needs Wayland with layer-shell. It has been used on Arch Linux with Hyprland and nowhere else yet, so expect
rough edges on other setups.

You need Rust, [Bun](https://bun.sh), CMake and a C++ compiler to build it, and WebKitGTK 4.1, gtk-layer-shell,
PipeWire, wl-clipboard and wtype to run it. On Arch:

```sh
sudo pacman -S --needed rust cmake base-devel webkit2gtk-4.1 gtk-layer-shell pipewire-audio wl-clipboard wtype
```

Then:

```sh
git clone https://github.com/Fazalkadivar21/squiggle
cd squiggle
./install.sh
```

Open Squiggle from your launcher. It offers to download the voice model the first time (730 MB).

Wayland has no global shortcut for a lone modifier key, so Squiggle reads the key from `/dev/input`. For that you have to
be in the `input` group: `sudo usermod -aG input $USER`, then log in again. That group lets any program you run read
your keyboard, so decide whether you are fine with it. Squiggle looks at its own key, Esc and which modifiers are held.
It stores no keys. Without the group you can still use `squiggle --toggle`.

## How it works

Audio is transcribed while you talk, in pieces of about 5 seconds and at every pause. Each piece is heard together with
the few seconds before it, so words at the edges keep their context, and the pieces are joined at the widest gap between
words ([stitch.rs](src-tauri/src/stitch.rs)). If you pause before the second tap, the text is already done.

English uses NVIDIA's Parakeet. Everything else (about 75 languages) uses tinyasr. On 67 LibriSpeech clips made to sound
like a quiet, noisy laptop mic, tinyasr got 22% of the words wrong and Parakeet 4%. That is a small, artificial test, so
take it as a hint.

Settings, history and models live in `~/.local/share/app.squiggle.desktop`. Audio is never saved.

## Credits

Squiggle started as a fork of [Handy](https://github.com/cjpais/Handy) by CJ Pais. Most of the code has been rewritten
since, but the overlay approach, the WebKitGTK renderer fix and the start and stop sounds come from there. If you want
something mature that also runs on macOS and Windows, use Handy.

- [Parakeet](https://huggingface.co/nvidia/parakeet-unified-en-0.6b) by NVIDIA, run by
  [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp)
- [tinyasr](https://github.com/dkaraush/tinyasr), Apache-2.0, vendored in `src-tauri/vendor/tinyasr`

Built with [Claude Code](https://claude.com/claude-code). MIT licensed.

## Developing

`bun install`, then `bunx tauri dev`. Run the tests with `cargo test` in `src-tauri`.
