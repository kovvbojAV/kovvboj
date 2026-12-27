# Outputs

Two things decide where your picture goes:

- **Surfaces**, in STAGE mode. A surface is a shape on the stage canvas that
  shows a source, such as the master, a deck, or a single layer, and can be
  warped to fit a real object.
- **Outputs**, in OUTPUT mode. An output is a projector, a screen, a
  stream, or a recording, and it draws one or more surfaces. OUTPUT also
  holds your lighting and laser outputs: see [Lighting](lighting.md) and
  [Lasers](lasers.md).

A new set has one surface, **Main**, showing the master across the whole
canvas, and one projector drawing it. For a single projector or screen, that's
all you need.

## OUTPUT mode

![OUTPUT mode: a projector and a headless output under VIDEO, and under LIGHTING an Art-Net output carrying the LED map and the 3D rig as well as its segment.](img/outputs.png)

Switch the centre column to **OUTPUT**. Every output is a card, grouped
under **VIDEO**, **LIGHTING**, and **LASER**. A card's top row has its on/off
tick, its name, a status light, and 🗑 to delete it. The **+** buttons after
the last card in a group add another.

The status light says:

| Light | Meaning |
|---|---|
| **OFF** | The output is turned off. |
| **STARTING** | It's on, but its window or sender isn't running yet. If it stays like this, it failed to start: check the log. |
| **LIVE** | It's running. This doesn't mean anyone is receiving it: NDI and Syphon don't report that. |
| **REC** | It's running and recording. |

### Projectors

Each projector is a window, usually made fullscreen on a projector or monitor.
The window is titled after the projector's name. Its card has:

| Control | What it does |
|---|---|
| **type** | What the output does. See below. |
| **size** | The output resolution. |
| **monitor** | Which display to go fullscreen on. |
| **surfaces** | Which surfaces this projector draws. Tick several to build one projector's picture out of several surfaces. |
| **rotate** | Rotate the whole output by 0°, 90°, 180°, or 270°, for a projector mounted on its side. |
| **Fullscreen** | Toggle fullscreen on the chosen monitor. |

**+ Projector** adds another one.

### Output types

| Type | What it does | Where |
|---|---|---|
| **Display** | Shows the picture in the window (the default). | Everywhere |
| **NDI** | Sends the picture over the network as NDI, named `kovvboj — <name>`. | Everywhere |
| **Syphon** | Shares the picture with other apps on this Mac. | macOS |
| **Spout** | Shares the picture with other apps on this PC. | Windows |
| **V4L2** | Publishes to a V4L2 loopback device, so the output shows up as a webcam. | Linux |
| **Recording** | Records this output to a file. See [Recording](#recording). | Everywhere |

The top bar shows a pill for each sender while it's live.

### Headless outputs

A headless output renders a **surface** without opening a window. Use it to
send a surface over NDI, Syphon, or Spout, or to record it, without using a
screen. **+ Headless** adds one. Each card has its own on/off tick,
**type**, **size**, and **surface**.

## STAGE mode: surfaces

![STAGE mode: the Main surface filling the canvas with the live master output, with an LED surface's placement drawn over it.](img/stage.png)

Switch the centre column to **STAGE**. The **SURFACES** tab lists your
surfaces and shows the canvas. **LIGHTING** places LED fixtures on the same
canvas (see [Lighting](lighting.md)).

- **+ Add Rectangle** and **+ Add Circle** add surfaces. To import shapes, type
  the path to an SVG or DXF file under **Import**.
- **Canvas** shows the canvas size in pixels. Every surface is placed in those
  pixels.
- **Live preview** shows the real output on the canvas. **Edit mode** lets you
  drag surfaces and their corners.

Select a surface to edit it under **Geometry**:

- **Name.**
- **Source**: what the surface shows. That's **Master** (the finished mix), a
  single deck or layer, or **Domemaster** for fisheye dome output.
- **Content mapping**:
  - **Fill** stretches the source over the surface on its own.
  - **Mapped** uses the surface's place on the canvas to decide which part of
    the source it shows. Several Mapped surfaces then tile one picture between
    them, which is how you spread one image across several objects or
    projectors.
- **Warp**: **Corner Pin** drags four corners to fit a flat surface seen at an
  angle. **Mesh** gives a grid of points for curved or uneven surfaces.

### Edge blend

With two or more overlapping projectors, tick the sides that overlap under
**Edge blend · all projectors**, below the surface's settings in the SURFACES
tab (Left, Right, Top, Bottom), to fade them into each other. The canvas shows
the fade bands. Each ticked side gets a **width** (how far the fade reaches)
and a **γ** (gamma), to even out the brightness where the two projectors
overlap. Edge blending runs on every projector's finished picture, after
warping, so the overlap lines up with what the projector actually throws.

## Recording

Record in either of two ways:

- **REC** in the top bar records the master. Click it again to stop. It also
  stops every output that's recording.
- An output with type **Recording** records just that output. If its take
  can't start, or stops without STOP (a full disk, or a codec your `ffmpeg`
  lacks), its REC turns off and a notice says so. It doesn't try again until
  you press REC. A projector that changes size while it records (going full
  screen, say) finishes the take and carries on in a new file, named `-2`.

Set the codec and folder in **Edit → Settings → Recording**:

- **Codec**: H.264, H.265, AV1, or ProRes 422. ProRes records to `.mov`.
- **Folder**: by default, a folder beside the open show named after it, so
  `Friday.kovvboj` records into `Friday Recordings`, where Finder shows it. A
  workspace that is a plain folder records into a `recordings/` folder inside
  it. **Choose folder…** sends every set's recordings somewhere else.
  On a Mac, opening a show in Documents, on the Desktop or on a removable
  drive can ask for access to that folder: it's where the show's recordings
  go. Allow it, or choose a recording folder.

The settings apply to every set, starting with the next recording.

> **FFmpeg.** Recording runs the `ffmpeg` program. The macOS and Windows
> packages include it. On Linux, install your distro's `ffmpeg` package.

## Deck windows

With the `projection` feature, click a deck's preview under the crossfader to
pop that deck out into its own window. Use this for a preview monitor, or to
send one deck somewhere on its own.
