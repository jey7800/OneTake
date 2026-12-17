# Teleprompter and recording controls

Open a project, choose **Teleprompter** before preview and paste plain text or simple Markdown. Choose **Done** to reveal the reader above the other windows. A script is limited to 100,000 characters. For example, try

    # Start with the result
    This is the **finished demo**.

    - Open the timeline
    - Point to the first marker

Headings use one to three hash signs followed by a space. Bullets accept a dash, plus, asterisk or bullet followed by a space. Double asterisks mark bold spans on one line. The reader does not load external content.

## Presenting

The reader starts at the top center of the primary display. Drag the text or the left side of the header to move it. Use the wheel for manual corrections, **Play** for timed scrolling and **Top** to rewind. At the end, scrolling stops. Play again to restart. Hiding also pauses the reader and clears click-through.

| Ctrl + Alt + key | Action |
| --- | --- |
| Space (F8 if Space is taken) | Play or pause the visible reader |
| T | Show or hide the reader |
| L | Lock or unlock the visible reader so clicks can pass through |
| R | Start or stop recording during preview |
| P | Pause or resume recording |
| M (K if available when M is taken) | Add a mistake marker |

The recording keys can be reassigned in Preferences. Check the actual bindings on the recording screen and in Teleprompter. Reader shortcuts are global while a project has a script. If a key is unavailable, use the panel buttons or clear **Click through** in Teleprompter.

During preview the floating bar shows status, elapsed time and marker count. Drag its timer to move it. Its buttons use the same commands as the studio. Recording and scrolling have independent pause controls. Wait for **Paused** before resuming the recording.

Opening Teleprompter temporarily hides the panels. Adjust size, opacity, scroll speed in logical pixels per second or bar visibility, then choose Done. **Recenter** returns both panels to the primary display. Close preview to edit the script. Keep a separate copy before leaving the project. OneTake saves reading preferences in settings.json and discards the script on project close. Pasting does not clear the Windows clipboard.

## Verification

Both panels use topmost layered Win32 windows and a double-buffered GDI renderer. The reader caches measured text runs and repaints visible lines at about 30 Hz during playback. Each window must pass SetWindowDisplayAffinity and GetWindowDisplayAffinity with WDA_EXCLUDEFROMCAPTURE before use. Failure hides the panels and raises a studio warning.

Run on an interactive Windows desktop with the Rust toolchain from the README.

    cargo test --release --workspace --locked --offline
    cargo test --release --locked --offline -p onetake protected_panels -- --ignored --nocapture
    cargo test --release --locked --offline -p onetake register_release -- --ignored --nocapture

The exclusion test creates a white plate and the production windows with synthetic content. It hides and restores both windows, starts scrolling, toggles click-through and samples one blue channel from one pixel per Windows Graphics Capture frame. It saves no desktop image. The test removes protection only from synthetic windows for negative controls.

| Sample | Protected | Unprotected |
| --- | ---: | ---: |
| White reference | 255 | 255 |
| Interactive reader | 255 | — |
| Click-through reader | 255 | 83 |
| Recording bar | 255 | 42 |

These measurements cover the tested Windows session and capture path. Other capture software, external cameras, remote sessions and mixed-DPI displays require separate verification. Before a live demo, use a short synthetic script, check the selected display and inspect a test take.
