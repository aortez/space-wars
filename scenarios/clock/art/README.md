# Approved Clock artwork

Each PNG in this directory replaces **one** built-in drawing. Keep the artist's source, drafts and screenshots outside the repository. Leave this directory empty of PNGs to use the original art throughout Clock.

## Check a submission

Ask for the changed PNGs with their original names. Open a copy in [Art Studio](../../../docs/clock-bird-studio.md) to check the animation, mirrored pose, and attachments. Use **Try in Clock** to check the result at room scale.

From the repository root, check one returned file without writing anything.

```sh
cargo run --locked -p scenario-clock --example import-clock-art -- "/path/to/spaceling.png"
```

The checker reports the canvas, recolored pixels and changes to the outline. Outline changes are allowed. Review the fit at moving joints before accepting them. Check both poses together for a crow or magpie.

## Accept one drawing

Once approved, repeat the command with `--apply`.

```sh
cargo run --locked -p scenario-clock --example import-clock-art -- --apply "/path/to/spaceling.png"
git status --short -- scenarios/clock/art
```

The command writes just `scenarios/clock/art/spaceling.png`. It keeps the visible pixels and removes metadata. A failed check leaves existing art intact. Rebuild the game. Verify the left pane in Art Studio and choose **Original** in Clock to check the default. To compare a fresh export, use a new folder. Existing local drawings take precedence when **Local PNGs** is active and Studio never overwrites them.

Commit only approved PNGs. In the pull request identify `scenarios/clock/build.rs` as their reader. It validates the PNGs with the same decoder as Art Studio and embeds the pixels in Clock. The normal templates, animation, and game physics remain available. Revert the PNG change and rebuild to restore the previous default.
