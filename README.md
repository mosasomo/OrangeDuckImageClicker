<p align="center">
  <img src="docs/banner.webp" alt="OrangeDuck Image Clicker">
</p>

<p align="center">
  <b>Watches your game and presses the button the moment it appears.</b><br>
  Even while you do something else. Even on a monitor that doesn't exist.
</p>

<p align="center">
  <a href="../../releases/latest"><b>⬇ Download for Windows</b></a>
  &nbsp;·&nbsp; <a href="#quick-start">Quick start</a>
  &nbsp;·&nbsp; <a href="#the-fake-monitor">Fake monitor</a>
  &nbsp;·&nbsp; <a href="#settings">Settings</a>
</p>

<p align="center">
  <img src="docs/demo.webp" alt="Pressing Start, then the game running on the fake monitor while six PUMP buttons are pressed" width="820">
  <br><sub>A real recording, cut to the presses.</sub>
</p>

## How it works

![Watch, find, press](docs/how-it-works.webp)

1. **Watch.** It takes a picture of the game window many times a second, even when other windows cover it.
2. **Find.** It looks for the round orange button by colour and shape, or for **any picture you give it**.
3. **Press.** It clicks the center or a pixel you choose, then puts your mouse back. You can also send a keyboard key instead.

It is made for the orange **PUMP** button in a Roblox gym game. For another button or game, add your own picture and choose the game from the list of running apps.

## Quick start

1. Get the zip from the **[Releases page](../../releases/latest)** and unpack it. Keep both programs in the same folder.
2. Open **`OrangeDuck Image Clicker UI.exe`**.
3. Pick a preset, for example **Recommended**.
4. Press **Start** and open your game.

Windows 10 / 11, no installer. The programs aren't code-signed, so Windows may say *"Windows protected your PC"* the first time. Click **More info → Run anyway**.

| Shortcut | Does |
|---|---|
| `F1` | Pause / resume |
| `F2` | Sounds on / off |
| `Ctrl` + `F2` | Box around the button on / off |
| `F3` | Quit |

You can change all of them on the **Shortcuts** page.

## The fake monitor

![You watch a video on your real monitor while the duck plays on a monitor that is not there](docs/fake-monitor.webp)

The game moves to an extra monitor that only exists inside Windows. Your real screen stays free, and the **Fake monitor** page shows a live picture of what the duck is doing.

It needs a free display driver. Install it once:

```powershell
winget install Parsec.ParsecVDD
```

Then switch on **Fake monitor**, or use the **Fake monitor AFK** preset, and press **Start**. When you pause or stop, the game comes back to your normal screen.

## Keep typing while it presses

![A 65 millisecond press between two stretches of normal typing](docs/quick-switch.webp)

Roblox ignores clicks while it isn't the active window. So the duck switches to the game, presses, and switches back in about **65 ms**. What you type or do with the mouse in that moment is held back, then handed to your own window, so it doesn't end up in the game.

## Settings

![The settings window: presets, fake monitor, image and search area](docs/settings.webp)

- **Presets:** Recommended, Fastest, Low CPU, Fake monitor AFK and Watch only, plus your own
- Under **Pressing** → **On find**, choose Left, Right, Middle or Key. To use the keyboard, select **Key** and press the key you want to send.
- **Your own picture:** choose a file, drop it on the window, or paste it with `Ctrl` + `V`
- **Click point** — Click the picture preview on the Image page, then use the arrow keys for one-pixel adjustments. **Center** resets the point. Mouse clicks follow that point when the match moves or changes size. Keyboard actions ignore it.
- **Search area:** draw a box on the screen so it only looks there
- **Sounds:** hear when the button is found, when it is pressed, and when the game closes
- **Box:** a frame around the button, yellow when found and green when pressed
- **AFK:** keeps the PC awake while it runs
- **Easy to undo:** double-click any setting to get the recommended value back, or use **Restore defaults** and **Undo**

Changes apply within about a second, with no restart. Everything is saved in `settings.txt` next to the program, so you can edit it by hand too.

## It doesn't find my button?

Take a screenshot while the button is visible, then use **Image → Test on a screenshot**. It tells you what it found, or why it said no.

- **A different button?** Cut out only the button and add it as your picture.
- **Finds the wrong things?** Raise **Image match**, or make the search area smaller.
- **Found, but the press does nothing?** Raise **Hold** to about 60 ms, or **Switch wait** a little.

## Good to know

- Some games don't allow auto clickers. Check the rules of your game first; you use this at your own risk.
- It only looks at the screen and presses the mouse. It doesn't read or change the game's memory or files.

## Building from source

Needs [Rust](https://rustup.rs) with the Visual C++ build tools.

```powershell
cargo build --release
cargo test --release
```

The two programs land in `target\release`. The only dependency is [`windows-sys`](https://github.com/microsoft/windows-rs).

<details>
<summary><b>What is in each file</b></summary>

| File | Job |
|---|---|
| `src/main.rs` | The clicker: screen capture, pressing, shortcuts |
| `src/bin/ui.rs` | The settings window, drawn in code |
| `src/detect.rs` | Finds the orange button by colour and shape |
| `src/template.rs` | Finds your own picture |
| `src/display.rs` | The fake monitor |
| `src/guard.rs` | Holds your typing during a press |
| `src/presets.rs`, `src/settings.rs` | Presets and `settings.txt` |

</details>

## Acknowledgements

The fake monitor uses the [Parsec Virtual Display Driver](https://github.com/nomi-san/parsec-vdd). The pictures in this README were made with AI, except the recording and the settings window.

Not connected to Roblox or Parsec.

## License

[MIT](LICENSE)
