# WW8L ADIF Magic

An editor for amateur radio ADIF log files on macOS, Windows and Linux, with purpose-built
tools for Parks on the Air (POTA) activation logs.

**Status: released, in use, and still being built.** Download it from the
[Releases](../../releases) page. See [DESIGN.md](DESIGN.md) for the full specification
and [CLAUDE.md](CLAUDE.md) for the invariants the implementation is held to.

## What it's for

POTA activators log with contest and digital-mode software — WSJT-X, MSHV, N1MM — none
of which know anything about POTA. The `.adi` files they produce are valid ADIF but
lack the `MY_SIG_INFO` field carrying the park reference, which POTA's uploader needs.
Every activation therefore requires the same manual edit: add a column, fill it with
the park reference on every row, save under a specific filename. Activations from
multiple parks at once ("n-fers") require that once per park, into separate files.

WW8L ADIF Magic makes that one button press — one park or ten, the same command, always
writing new files and never touching the log that came off the radio.

Around that it does the editing a log actually needs:

- **Grid editing.** Every field of every QSO in a spreadsheet, with full undo. Columns
  sort on any header.
- **Row selection and deletion.** Real logs accumulate several sessions; trimming to the
  contacts that were part of the activation is part of preparing the upload. Cut, copy
  and paste move whole QSOs, as ADIF text.
- **Find duplicates.** QSOs that repeat, every one shown before any is removed.
- **Fill from QRZ.** Name, location and zone fields for callsigns you would otherwise
  type by hand. Empty cells only — it never overwrites something you entered.
- **Find and replace (⌘F, or Ctrl+F).** Across every column at once. Replace acts on the
  selected QSOs or on every match, as one undoable edit.
- **Delete a column.** Right-click its header. Undoable, and undo puts it back in place.

And underneath all of it, the guarantee the parser is built around: **a file opened and
saved without edits is byte-identical to the one that came in.** Not merely
field-preserving — identical, down to field-name casing, zero-length fields, line
endings and header bytes. Vendor extensions and fields the app has never heard of
survive untouched, because nothing it does not understand is ever rewritten.

The single exception is a field whose declared length is wrong: that gets written back
correct, and the app tells you it did. Reproducing it faithfully would be preserving
corruption rather than preserving data.

It is not a logger, and it never uploads your log anywhere — you upload to POTA
yourself.

It makes exactly one kind of network connection: a QRZ callsign lookup, to fill in
station details you would otherwise type by hand. It happens only when you invoke it,
only if you have entered QRZ credentials, and it sends one callsign — never your log,
never a file. With no credentials stored, the app never opens a connection at all. There
is no telemetry, no update check, and no analytics.

## Installing

Download the file for your system from the [Releases](../../releases) page.

| System | File |
|---|---|
| macOS 14 or later, Apple or Intel | `macOS.dmg` |
| Windows 10 or 11, 64-bit Intel or AMD | `Windows-setup.exe` |
| Debian, Ubuntu and relatives, 64-bit Intel or AMD | `Linux.deb` |
| Other Linux, 64-bit Intel or AMD | `Linux.AppImage` |

The app is not signed by a paid developer account, which this project does not have, so
your system may object the first time. That is expected, and not a sign that anything is
wrong with the download.

**macOS.** Open the `.dmg` and drag **WW8L ADIF Magic** onto **Applications**. Then:

1. Double-click the app. macOS blocks it; dismiss the warning.
2. Open **System Settings › Privacy & Security**.
3. In the **Security** section a message names WW8L ADIF Magic. Click **Open Anyway** and
   confirm.

On macOS 14 you can control-click the app and choose **Open** instead. Or, in Terminal:

```sh
xattr -dr com.apple.quarantine "/Applications/WW8L ADIF Magic.app"
```

**Windows.** Run the setup program. If SmartScreen appears, choose **More info**, then
**Run anyway**.

**Linux.** Install the `.deb` with `sudo apt install ./` and its name. For the AppImage, make
it executable with `chmod +x` and run it. An AppImage installs nothing, so double-clicking a
log will not open it; open logs from inside the app.

### Coming from an earlier version

Through `v26.12.21` this was a different app, for the Mac only. The new one takes its place
in Applications. It starts with fresh settings, so expect to enter your QRZ username and
password again. Your logs are not affected.

## Building from source

Requires [Rust](https://rustup.rs), and on Linux the packages that
[Tauri lists](https://tauri.app/start/prerequisites/#linux).

```sh
cargo test                  # the core's tests, including round-trip fidelity
cargo run -p adifmagic      # the app
Scripts/preview.sh          # on a Mac: builds target/WW8L ADIF Magic.app
```

`crates/core` is everything that decides what happens to a log, and `crates/app` is the
windows around it. `Sources/` holds the earlier Mac app, kept because the two cores are
checked against each other.

If you are working on the project rather than just building it once, enable the pre-push
hook, which runs `Scripts/ci-local.sh` before every push. It needs a Mac.

```sh
git config core.hooksPath .githooks
```

## License

GNU General Public License v3.0 or later. See [LICENSE](LICENSE).

In short: you may use, study, modify and share this program freely. If you distribute a
modified version, you have to make your source available under the same terms — so this
stays open for whoever comes after you. And, as with any licence of this kind, the
program comes with **no warranty of any kind**; you use it at your own risk (GPL §§15–17).

Copyright © 2026 Tim Annable.

This is a clean-room implementation written against the public ADIF specification at
[adif.org](https://adif.org). It is not derived from, affiliated with, or endorsed by
any other ADIF editing tool.
