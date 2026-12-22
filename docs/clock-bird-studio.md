# Clock bird studio

Extract the Windows ZIP to a folder you can write to and double-click
`clock-art.cmd`. Click **Open PNG folder**. The studio creates the drawings
in `Clock Art` beside the launcher. It keeps your edits when you reopen it.

## Try a first edit

1. Open `duck.png` in your pixel editor. Zoom in and paint a few wing
   feathers. Keep the canvas at 13 × 8 pixels and leave the background clear.
2. Save over `duck.png`. The right side of the studio updates automatically.
   The small birds in the corners show how the colors read at a glance.
3. Turn on **Animate** to see the feet move, the head lean and the feet
   tuck up. Check both directions, the scarf and the light background.
4. Send back just the PNGs you changed, along with any notes on the look
   you were aiming for. Keep layered working files in your own project.

| File | Canvas | What to check |
| --- | --- | --- |
| `duck.png` | 13 × 8 | The feet, scarf and ledge-grab wings are drawn separately. Leave them out of the PNG. |
| `crow.png` | 14 × 11 | The tail and head should read clearly when the wing rises. |
| `crow-peck.png` | 14 × 11 | The feet should stay planted as the head goes down. |
| `magpie.png` | 18 × 12 | The coin should meet the end of the bill. |
| `magpie-peck.png` | 18 × 12 | Check the coin when the head is down. |

Draw each bird facing right. The flying wings, scarves and coin come from
the game. The crow and magpie have feet in their PNGs. Select a pecking
pose and turn on **Animate** to alternate it with the standing bird.

## Saving and recovery

Save each pose as one still PNG at its original size, with fully opaque or
fully transparent pixels. Indexed colors work. Keep the file under 1 MiB.
Turn off smoothing if the studio reports partial opacity. A failed save
leaves the most recent good drawing visible. Correct the file and save again.

To start a drawing over, move its PNG to a backup folder and reopen the
studio. It will recreate just the missing file. Keep a separate copy of
your work before extracting a newer game release.

The studio uses Clock's drawing code and sample poses. A silhouette warning
means pixels became solid or clear. You can still preview the design. Mention
the change when you send it back so we can check clearances and attachments
in the game. Previewing a file leaves regular games and their physics unchanged.

## From a source checkout

Open the studio with a chosen folder or export the originals without a window.

```sh
cargo run --locked -p engine-client -- --clock-art "target/Clock Art"
cargo run --locked -p engine-client -- --export-clock-art "target/Clock Art"
```

## Checking a Windows build

Use the same trusted ZIP at all three stages. Record its SHA-256 so everyone
can tell which build was tested. Keep the screenshots and logs outside Git.

1. **Wine on Linux.** Run the command below with the artist kit or a nightly
   containing the studio. It uses a disposable Wine prefix and Xvfb. It checks
   the five exported PNGs, compares both panes through an edit, a broken save
   and recovery, switches poses, checks animation and reopens the studio after
   removing one drawing. It prints the directory with screenshots and a log.
   Install Wine with a working 64-bit loader, Xvfb, xauth, Python 3, Pillow,
   Python Xlib and a TrueType font such as DejaVu Sans.

   ```sh
   python3 tools/test-clock-art-wine.py /path/to/Clock-Bird-Studio-Windows-x64.zip
   ```

2. **Windows VM.** Start with a clean Windows desktop. Copy the ZIP into the
   guest and use Explorer's **Extract All** in a writable folder with spaces.
   Launch `clock-art.cmd`, click **Open PNG folder** and check the five files.
   Try the first edit above. Check the small and large previews and switch
   poses with animation on. Close the studio, move one unedited file aside,
   then reopen. The missing drawing should return and the edited duck should
   stay intact. Record any Windows warnings or missing dependencies. Keep the
   captures before restoring the VM.

3. **Artist's PC.** After the first two passes, have the artist try the same
   ZIP with their usual pixel editor and display scaling. Ask which step was
   confusing, whether saving updated the preview and whether the art remained
   clear at both sizes. A changed PNG and any warning text are useful feedback.
