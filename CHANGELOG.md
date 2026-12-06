# Changelog

## Unreleased

- The "Write protect" list is as wide as its longest item, so "Code 7 - No chip selected" and its
  translations are no longer cut off.
- The "What do you want to program?" field is as wide as its longest item in the language, and
  "Update EB Firmware" follows it.

## 0.1.1

- Status bar under the tabs: whether a programmer is connected, its type and ID (or that it is
  connected without USB access), and whether it sees a chip.
- The SmartRF04EB clone (`11A0:EB20`) reports a CC2530 even with no chip connected. The device
  list now asks the chip itself (debug mode and status, then lets it run) and shows "N/A" when no
  chip answers; a clone without a chip is looked at again every 3 seconds, so a chip connected
  later appears without plugging the programmer in again.

## 0.1.0

- GUI on GPUI: the main window with the System-on-Chip, MSP430 and evaluation board tabs, and
  the Information Page dialog.
- cc-tool 0.26 ported to Rust (library and CLI), with the SmartRF04EB clone patch.
- Ubuntu (Yaru) look with automatic light and dark theme and the system accent colour; the IEEE
  field fits the whole address.
- Interface in English, German, Spanish, French, Portuguese, Russian and Chinese. The language
  button in the title bar switches it while the program runs; the choice is kept in the
  settings (`Language`). At the first start the system locale decides. The translations are in
  `assets/lang/*.lng`. Labels and fields move to fit the width of the translated texts.
- Tooltips on the IEEE location (factory / own address), the debug interface speed, Read IEEE,
  Write IEEE, the chip type of CC243x, "Retain IEEE address" and the flash lock; an example in
  the empty page list of the flash lock.
- A right click on the IEEE field opens a menu with "Copy IEEE address".
- USB access check: at start, and when a connected programmer cannot be opened, the program
  looks for a udev rule. It offers to install one through `pkexec`, or shows the commands to
  run by hand.
- Main menu in the title bar: the state of the USB access rule, "Install USB access rule…" and
  "Remove USB access rule…" (through `pkexec`, with the commands to run by hand as a fallback).
- AppImage build (`packaging/build-appimage.sh`) with its own icon and desktop entry. The window's
  app ID is `cc-flash-prog`.
- Named CC Flash Programmer (binary `cc-flash-prog`). The settings moved to
  `~/.config/cc-flash-programmer/settings.ini`, the udev rule to
  `/etc/udev/rules.d/70-cc-flash-programmer.rules`, the variables to `CC_FLASH_LOG` and
  `CC_FLASH_FONT`. The settings and the rule of the former name keep working: the old settings
  are read until the first save, the old rule counts as installed and is replaced or removed
  from the menu.
- No pictures on the bootloader tab.
- Fixed two cc-tool bugs:
  - flash reads that cross a bank boundary;
  - the CC243x page erase was given a page index where a byte offset is needed.
