# CC Flash Programmer for Linux

A desktop tool for Linux that programs Texas Instruments CC-series wireless chips through a
CC Debugger or a SmartRF04/05 evaluation board.

<p align="center">
  <img src="img/app.png" alt="The CC Flash Programmer window" width="635">
</p>

- Erases, programs, verifies and reads the flash of CC111x, CC243x, CC251x and CC253x/CC254x
  chips from Intel HEX files, and can append to the flash and patch bytes on the fly.
- Reads and writes the IEEE (MAC) address of ZigBee chips, and can keep the chip's own address
  when it is reprogrammed.
- Sets flash write protection and the debug lock, and reads the chip's information page.
- Finds the connected programmers by itself, checks the USB access and installs or removes the
  udev rule it needs.
- Looks at home on the Ubuntu desktop: it follows the light or dark theme and the accent colour
  of the system, and speaks English, German, Spanish, French, Portuguese, Russian and Chinese.
- One self-contained binary written in [Rust](https://www.rust-lang.org/) with
  [GPUI](https://www.gpui.rs/), the UI framework of the Zed editor; the programming engine, a
  Rust port of [cc-tool](https://sourceforge.net/projects/cctool/), is built in.

## Crates

| Crate | Content |
| --- | --- |
| `crates/cc-tool` | Library: USB access, chip drivers (CC111x, CC243x, CC251x, CC253x/254x), Intel HEX. The binary `cc-tool` has the options and texts of cc-tool 0.26 |
| `.` (root package) | The GUI `cc-flash-prog` |

## Supported programmers

- CC Debugger (`0451:16A2`)
- SmartRF04EB (`11A0:DB20`, and the clone `11A0:EB20`)
- SmartRF05EB (`0451:16A0`)

The user needs USB access to the device through a udev rule. At start the program looks for
a rule for each supported programmer in the udev rule folders (`/etc/udev/rules.d`,
`/run/udev/rules.d`, `/usr/lib/udev/rules.d`, `/lib/udev/rules.d`). It also checks the connected
programmers it cannot open. When a rule is missing, the program offers to install
`/etc/udev/rules.d/70-cc-flash-programmer.rules`. It does so through `pkexec`: the desktop
asks for the administrator password. It then reloads the rules and applies them to the
connected devices. When `pkexec` fails, it shows the commands to run in a terminal and can copy
them. The main menu of the title bar (the button with three lines) shows whether the rule is
installed and installs or removes it the same way: removing deletes the file, reloads the rules
and applies them, so the programmers are root's again (an access list of the session may stay
until a programmer is plugged in again). The rule it installs:

```
SUBSYSTEM=="usb", ATTR{idVendor}=="0451", ATTR{idProduct}=="16a2", MODE="0666", TAG+="uaccess"
SUBSYSTEM=="usb", ATTR{idVendor}=="11a0", ATTR{idProduct}=="db20", MODE="0666", TAG+="uaccess"
SUBSYSTEM=="usb", ATTR{idVendor}=="11a0", ATTR{idProduct}=="eb20", MODE="0666", TAG+="uaccess"
SUBSYSTEM=="usb", ATTR{idVendor}=="0451", ATTR{idProduct}=="16a0", MODE="0666", TAG+="uaccess"
```

## Build

```sh
cargo build --release
./target/release/cc-flash-prog
```

The code needs [Rust](https://www.rust-lang.org/tools/install) 1.100 or newer (edition 2024);
`rust-toolchain.toml` selects the latest stable toolchain.

[GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) is taken from the Zed
repository at a fixed commit (see `Cargo.toml`). It needs Wayland (GNOME, KDE, wlroots). libusb
is built in, through the `vendored` feature of rusb.

### AppImage

```sh
packaging/build-appimage.sh /path/to/appimagetool-x86_64.AppImage
./dist/CC_Flash_Programmer-0.1.2-x86_64.AppImage
```

The script builds the release binary and adds the desktop entry and the icon
(`packaging/cc-flash-prog.desktop`, `packaging/cc-flash-prog.svg`). It packs them with
appimagetool, which also runs without FUSE. The binary links only glibc and libxkbcommon. It
needs the glibc of the build system or newer, so build on the oldest distribution you target.

## Language

The interface is in English, German, Spanish, French, Portuguese (Brazil), Russian or Chinese
(simplified): the languages of firmware-config-rs. The button at the left of the title bar
("EN", "DE", …) opens the choice; it applies at once and is kept for the next start. At the first
start the language follows the system locale (`LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG`), and
English when the locale has none of them. Without client-side decorations (KDE, for example) the
choice is at the top right of the window.

The translations are in `assets/lang/<code>.lng`, built into the program: an `EN:>` line with the
English text, then the line of the language (`DE:>`, …) with its translation; `\n` is a line
break. A test checks that every file translates every text, with the same `{}` places. Chinese
needs a CJK font (Noto Sans CJK), which GPUI finds by itself.

## Settings

The settings are kept in `~/.config/cc-flash-programmer/settings.ini`: the window, the mode, the tab
and the language (`Language`: `en`, `de`, `es`, `fr`, `pt`, `ru` or `zh`) in `[Main]`, and the
fields of each tab (flash image history, actions, IEEE address, flash lock and so on) in a
section of their own.

## Environment

| Variable | Effect |
| --- | --- |
| `CC_FLASH_LOG=/path/file.log` | Logs all USB traffic, like `cc-tool --log` |
| `CC_FLASH_FONT=<family>` | Uses this font in place of the desktop's interface font (Ubuntu Sans) |

## Not supported

MSP430 programming, the evaluation board application over USB or a serial port, the SmartRF04EB
bootloader through the EC2 serial adapter and the "Update EB Firmware" button have no
counterpart in cc-tool. Their tabs are shown, but they cannot program. Writing the Information
Page is not supported either.

## License

GPL-2.0-only, the license of cc-tool. The programming engine in `crates/cc-tool` is a port of
cc-tool 0.26, Copyright (C) 2011 George Stark:

- original project: <https://sourceforge.net/projects/cctool/>
- source mirror on GitHub (the source of the Debian package): <https://github.com/dashesy/cc-tool>

SmartRF and CC Debugger are trademarks of Texas Instruments. They name the hardware the program
works with; the program is not made or endorsed by Texas Instruments.
