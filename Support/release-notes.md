## Which file

| System | File |
|---|---|
| macOS 14 or later, Apple or Intel | `WW8L-ADIF-Magic-@VERSION@-macOS.dmg` |
| Windows 10 or 11 (64-bit Intel or AMD) | `WW8L-ADIF-Magic-@VERSION@-Windows-setup.exe` |
| Debian, Ubuntu and relatives (64-bit Intel or AMD) | `WW8L-ADIF-Magic-@VERSION@-Linux.deb` |
| Other Linux (64-bit Intel or AMD) | `WW8L-ADIF-Magic-@VERSION@-Linux.AppImage` |

## Opening it the first time

Your system may object, because the app is not signed by a paid developer account. That is expected, and you only do this once.

- **macOS:** double-click the app and dismiss the warning. Then open **System Settings › Privacy & Security**, find WW8L ADIF Magic in the **Security** section, and choose **Open Anyway**.
- **Windows:** if SmartScreen appears, choose **More info**, then **Run anyway**.
- **Linux `.deb`:** `sudo apt install ./WW8L-ADIF-Magic-@VERSION@-Linux.deb`
- **Linux AppImage:** `chmod +x WW8L-ADIF-Magic-@VERSION@-Linux.AppImage`, then run it. It installs nothing, so open logs from inside the app.

## Your log files

The only thing that writes to the file you opened is Save. Stamping parks always writes new files, and a log saved without edits is byte-identical to what came in.

## Reporting a bug

[Open an issue](https://github.com/ww8l/adif-magic/issues/new) with your system, the version, what you did, and what happened. Issues are public: leave out your QRZ password, and attach a log only if you are happy for anyone to read it.
