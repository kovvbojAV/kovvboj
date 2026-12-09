# Lasers

> **Experimental, and not yet tested with real hardware.** Laser output,
> including the optimiser, the safety thresholds, and the DAC transport, has
> been built and checked on screen, but hasn't yet driven a real laser DAC.
> Show lasers can blind people. Follow your local laser-safety rules, keep a
> hardware interlock or E-stop within reach, and never scan an audience with
> an untested setup.

Laser output needs a build with the `laser` feature. Hardware output needs
`laser-dac`, which pulls in libusb and CMake. The release builds include both.

## How lasers differ from video

A laser doesn't draw pixels. It traces a **path**: a list of points, each with
a position, a colour, and a *shape number* that starts a new stroke. So laser
content never goes through a layer, a chain, or the crossfader. Lasers run as
**laser decks**, a pipeline of their own, alongside the video mixer.

The content is **MadMapper laser materials**, shaders that generate paths
rather than images. About 98 of MadMapper's 109 compile and run.

## Content: the LASERS tab

In STAGE mode, the **LASERS** tab sits next to SURFACES and LIGHTING. That's
where the beam's content and placement live:

1. **Material**: pick a laser material (**Browse…**, then **Load**).
2. **Watch the preview.** It shows the path the laser will draw. Tick
   **Show blanked travel** to see the blanked jumps between strokes as well.
   That's where a laser looks wrong first, so check them before you arm
   anything.
3. **Path settling**: blank dwell, corner dwell, and stroke repeats give the
   mirrors time to keep up. **Skip dark strokes** drops strokes too dark to
   see.
4. **Scan region** and **Field correction**: where the beam lands on the
   canvas, and the corner-pin applied to it.

## Output: the LASER card

In OUTPUT mode, the **LASER** card is the hardware side. Its status light
reads **ARMED** (red) whenever a deck is armed, **SAFE** when a DAC is
connected and nothing is armed, **LOST** if the DAC dropped, and **NO DAC**
otherwise.

1. **Scanner**: points per second and refresh rate. **Retune** applies them.
2. **DAC**: **Scan for DACs** finds laser DACs, then **Connect** and
   **Disconnect**.
3. **Arm**: nothing leaves the DAC until the deck is **ARM**ed. The safety
   layer also blanks the beam if the scan stops moving (scan-fail).

## BLACKOUT

While any deck is armed, a red **BLACKOUT** button sits in the top bar, in
every mode. It disarms every deck, stops a camera alignment that's running,
and blanks the DAC at once.

## Aligning with a camera

The **Camera** section fits the laser's output to a region using a camera.
It's in STAGE → LASERS. **Start** projects targets and measures where they
land, **Solve** computes the corner-pin, and **Cancel** stops. The output has
to be connected and armed in OUTPUT first: calibration won't arm it for you.
It only steps while it's on screen, so stay on the LASERS tab until it's
done.
