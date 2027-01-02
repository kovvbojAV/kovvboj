# Lighting

KOVVBOJ can drive lights from the picture: pixel bars, LED strips, and DMX
fixtures. Each light samples the colour at its spot on the stage canvas, and
KOVVBOJ sends the result as DMX over **sACN (E1.31)** or **Art-Net**.

There are two ways to place lights:

- **Lighting outputs with segments** suit fixtures in a known layout: a row
  of pars, a pixel bar, or a grid. You describe where the fixtures sit and how
  they're patched.
- **LED surfaces** suit addressable strips in an arbitrary shape. You find
  each LED's position with a camera in **View → Calibrate**, then play the
  picture back onto them.
- **A 3D rig** suits pixel bars placed in space: a glTF model of the rig,
  in **STAGE → 3D** (builds with the `spatial` feature).

Everything goes out through **lighting outputs**, the cards in
**OUTPUT → LIGHTING**. An output is one DMX stream to one place, and it can
carry segments, the LED strip and the 3D rig together. Where the lights sit,
and how they're patched, is in **STAGE → LIGHTING**, next to the canvas they
sample.

![STAGE → LIGHTING: the LED surface's map file on the left, its 20 LEDs placed in a green quad on the canvas above a segment's region, and below the canvas an Art-Net lighting output with one segment.](img/lighting.png)

## Lighting outputs and segments

In **OUTPUT**, click **+ Lighting**. An output is one DMX stream, and its card
has:

| Field | What it does |
|---|---|
| ☑ and name | Turn the output on or off, and name it. |
| **protocol** | **sACN** or **Art-Net**. |
| **dest IP** | Leave it empty to send sACN multicast, or Art-Net broadcast. Otherwise, put a node's IP here. It applies when you press Enter or leave the field, and only if it's an IPv4 address; Escape cancels. (One saved by an older version that isn't an address is flagged, and falls back to multicast or broadcast.) Priority and fps apply the same way when typed. |
| **priority** | sACN priority (100 by default). When several sources send the same universe, the higher priority wins. |
| **fps** | How often to send (44 by default). |
| **gamma** | Output gamma curve (2.2 by default). LEDs look better with gamma applied. |

Open **Activity** on the card to see each universe's level as it's sent.

An output holds **segments**, and each segment is a group of fixtures. They're
in **STAGE → LIGHTING**, grouped under each output's name. Click
**+ Add segment** and set:

- **source**: where the segment samples from. **Manual region** is a
  rectangle on the canvas (**u0 v0 u1 v1**, from 0 to 1). Otherwise, pick a
  surface.
- **grid**: the number of fixtures, as columns × rows. A pixel bar of 18 is
  `18 × 1`.
- **scan order**: how the grid is walked into patch order. It sets the corner
  the first fixture sits in, whether rows or columns come first, and
  **serpentine**, where every other row runs back the other way, as most pixel
  mats are wired.
- **profile**: the fixture's channel layout. The built-in profiles are
  **RGB**, **GRB**, **BGR** (3 channels), **RGBW**, **RGB + Dimmer**, and
  **Dimmer + RGB** (4 channels). The full list is under **Fixture Profiles**.
- **start universe** and **start channel**: where the first fixture is
  patched. The rest follow on, using the profile's channel count. Art-Net
  accepts universe **0** through **32767**; sACN starts at universe 1.
- **colour**: trims applied after gamma. These are brightness, per-channel
  red/green/blue gain, a master dimmer (for fixtures with a dimmer channel),
  the white mode (for RGBW), and optional amber and UV derived from the
  colour.

The segment is drawn on the canvas, so you can see which part of the picture
each fixture takes.

## LED strips: calibrate, then play

Addressable strips (WS281x and similar) behind an sACN or Art-Net pixel
controller have no known position. KOVVBOJ finds each LED with a camera. This
needs a camera, and a build with the `webcam` feature, which the release
builds include.

### 1. Calibrate (View → Calibrate)

Point a camera at the strips, then open **View → Calibrate**. Under
**LED Calibration**, set:

| Field | What it's for |
|---|---|
| **LED count** | How many LEDs to map. |
| **Start universe**, **Start channel** | Where the strip is patched. |
| **Color order** | The strip's order, for example RGB or GRB. |
| **On level** | How bright each LED flashes. Lower it if LEDs bloom into their neighbours on camera. |
| **Detect threshold** | How bright a spot has to be to count as the lit LED. |
| **Hold frames** | How long each LED stays lit. Raise it for a slow camera. |
| **Camera index** | Which camera to use. |
| **sACN priority** | The priority the flashes are sent at. |
| **Output file** | Where to save the map (`ledmap.json`). |

Press **▶ Start calibration**. KOVVBOJ first holds every LED off and says
*Hold still — capturing reference…*. It captures the unlit room so it can
subtract it, and after that only the flashing LED shows up. Then it lights
the LEDs one at a time and records where each appears. Keep the camera and
the strips still until it finishes. It saves the map to the output file.

Closing the window stops a calibration that's still running, and so does
anything that keeps it from being drawn for a second: closing KOVVBOJ's main
window on macOS (which only hides it), or a dialog that holds the app up. The
strip goes dark, and you start it again.

Calibration sends its flashes on its own, over sACN multicast. While it runs,
every lighting output leaves the universes it flashes alone, so nothing fights
the flashes, the strip's own output included. Art-Net universe N is taken as
sACN universe N, as the LED map's own channels are. A node that numbers them
differently (Art-Net 0 as sACN 1, say) can still get its Art-Net output over
the flashes: switch that output off while you calibrate. An Art-Net-only node
can't be calibrated, and its outputs on those universes pause for the run.

### 2. Play back (LED surface)

In **STAGE → LIGHTING**, click **+ Add LED surface**, type the path of your
map under **Map file**, and click **Load**. It shows how many LEDs loaded.
Drag the green corner handles on the canvas to place and warp the map over
the part of the picture it should show. Then, on a lighting output's card in
**OUTPUT → LIGHTING**, click **+ LED map** to send it with that output. Each
LED goes out at the universe and channel in its map, so the output's
protocol, address and priority apply to it. One output carries the strip.

A set saved before outputs carried the strip, with the strip switched on,
gets an output of its own when it opens: **LED**, sACN multicast, at the old
priority.

## A 3D rig

A rig is a glTF file (`.gltf` or `.glb`) you build in a 3D tool such as
Blender and export. KOVVBOJ reads it; it doesn't edit it.

- **Pixel bars** are objects named `LED_…`. Put the origin at the middle of
  the bar, with its local **+Y** running from the first pixel to the last.
  Give each two custom properties: `pixels` (1–170) and `length` (metres).
  An optional third, `port` (text or a number), names the controller output
  the bar is wired to: each new port starts at channel 1 of the next
  universe, so keep a port's bars together.
  In Blender's glTF export, tick **Include → Custom Properties**, or the
  bars won't load.
- **Surfaces** are meshes named `SURFACE_<name>`, UV-unwrapped. Each shows
  the STAGE surface called `<name>`: its source, cropped to it.
- **Virtual projectors** are perspective cameras named `PROJECTOR_<name>`.
  They place the STAGE projector called `<name>` when you choose it as the
  **Source** (below): it throws what that projector shows onto the model,
  from the camera's position and lens, a previs of the real projector. A
  projector the model doesn't name starts 6 m in front of the middle of the
  scene, aimed at it, for you to move into place. It lights the faces turned
  towards it, but doesn't yet stop at objects, so it
  also lands on what's behind them. A `SURFACE_` mesh already shows its
  picture, so it takes no projector light; give a screen a plain name to see
  a projector land on it.
- Anything else in the model is scenery.

Load the file under **Rig** in **STAGE → 3D**. The inspector's **Source**
picks what the bars sample: the master, a deck, a layer, a surface, or a
projector. A picture is projected through the rig, so each pixel takes the
colour where it sits. A projector (or **All projectors**, with more than one
in OUTPUT) is the only kind that appears in the scene: it throws its light
there, and each pixel takes the light that lands on it, added up where beams
overlap, dark outside every beam.

To match a projector to the real one, open **Projector <name>** in the
inspector and nudge it: **move** x, y and z (metres), **yaw** and **pitch**
(degrees, about the projector itself), and **lens** (degrees added to its
field of view). **Reset to the model** puts it back. A projector keeps
drawing for the 3D view even while its window is hidden behind others.

The rig only runs while something uses it: while **STAGE → 3D** is on
screen, or while an enabled lighting device sends it. Otherwise it rests and
costs nothing. **Bypass** in the inspector holds it still even then: the view
says *Bypassed*, and a device sending it holds the last look it had. Bypass
is saved with the set.

![STAGE → 3D: the rig list with its surface, projector and bars' addresses on the left, the cube of LED bars in the 3D view with the master on its backdrop, and below, the source and the rig's colour trims.](img/stage-3d.png)

The rig's DMX goes out with a lighting output. On the output's card in
**OUTPUT**, click **+ 3D rig**, set where it starts (**U** and **ch**), and
pick the bars' **profile** (RGB, GRB, RGBW, and the rest of the fixture
profiles). Each pixel takes the profile's channels, through the output's
gamma, as a segment's do. Its colour trims (brightness, gain, dimmer and
white) are under **Colour** in the 3D layer's inspector. The bars are patched
one after another from the start, in the order the rig list shows them, and
each new `port` starts at channel 1 of the next universe (bars without one
count as one port). A bar that fits in a universe is never split; a longer one carries on into the next
universe a whole pixel at a time. The rig list in **STAGE → 3D** shows every
bar's address.

The rig shares the output's stream with its segments, so they can share a
universe on different channels. Only one output carries the rig.

## Checking your patch

Two things to check when the colours or positions come out wrong:

- **Wrong colours**: the profile or colour order doesn't match the fixture.
  Try GRB for most WS2812 strips.
- **Nothing lights**: check the universe and channel, and whether your node
  wants multicast (empty dest IP) or unicast (its IP). Then check that
  another sender isn't winning on priority. The output's **Activity** in
  OUTPUT shows whether anything is being sent at all.
- **Flicker**: two outputs are sending the same universe to the same place.
  Each packet carries the whole universe, so they blank each other's
  channels. **STAGE → LIGHTING** warns under **Patch overlaps**. Move one
  output to other universes, or put both sets of lights on one output.

## Looks for a kovvito box

A kovvito box plays LEDs on its own, without KOVVBOJ. It can show a
*look*: one shader layer, with its values, its modulation and its effects,
rendered on the box at 320×180 and timed by the box's clock.

To make one, select an ISF shader layer and click **Export look…** in the
inspector, next to **Save to library**. Pick a folder. KOVVBOJ writes two
files, named after the layer: `<name>.fs` (the shader) and `<name>.json`
(its values and modulation, and its effects: each one's shader, values and
modulation, in order). Upload both on the box's LEDs page. Over MCP,
`export_look` writes them into the workspace's `kovvito/looks` folder.

The box shows the shader and the layer's switched-on effects, up to eight,
nothing else. After an export, a notification lists what the box won't
show. For example:

- the layer's opacity, group and master effects, and the other layers in
  the mix;
- effects after the first eight;
- **Sync** on the shader's clock: the box runs TIME at the clock's pace
  times **Speed**;
- `PHASE_INPUTS`, which run at rate 1 on the box;
- modulation of the shader clock's **Speed**, **Sync**, **Division** or
  **Restart**: the box sets Speed once, when it loads the look;
- modulation of modulation;
- modulation of colour inputs, which does nothing in KOVVBOJ either.

A free-running LFO on the box follows the clock, so two boxes stay in step.
The beat comes from the DJ decks (Pro DJ Link) while they play, and
otherwise from the box's line-in, which also gives the audio bands.

### A whole show: File → Export for kovvito…

The window lists your shader layers and your lighting outputs. Untick what
you don't want, click **Export…** and pick a folder. It writes:

- `looks/<name>.fs` and `looks/<name>.json` for each look;
- `<output>.ledmap.json` for each lighting output: one map per box, since
  each box drives one LED controller.

A map lists every LED the output sends, in wiring order, at its own universe
and channel, and at the point of the picture it shows in KOVVBOJ. So the
same controller setup works from KOVVBOJ and from the box, and the box
shows what KOVVBOJ's preview shows. A map's universes belong to its
output's protocol (Art-Net or sACN), and the map doesn't say which: set the
box to the same protocol (`LED_PROTOCOL`). For sACN, tick **Multicast** in
WLED's E1.31 settings: the box multicasts each universe. Upload the map on
the box's LEDs page.
Two boxes can share one look: each box's map covers its own part of the
picture.

When no two LEDs that are apart at 320×180 would share a pixel at 160×90,
the export says so. A box can then render at `PIXELS_SIZE=160x90`, a
quarter of the work, and show the same LEDs apart. That's worth doing for
a heavy look on a small or sparse rig.

Where each LED sits:

- **Segments:** the centre of each cell of the grid.
- **LED surface:** its map, moved by the corner handles.
- **3D rig:** seen from the front. The rig samples a 16 m square facing
  front, and ignores depth. LEDs outside that square show its edge, and the
  export says how many.
- **3D rig lit by a projector** (Source **Projectors**): where the beam lands
  on it. Only one projector's beam may reach the rig: where beams overlap
  the light adds up, so there's no single picture. That projector must
  show the master: the stage has no surfaces, the projector isn't rotated,
  and the dome and edge blending are off. LEDs outside the beam are left
  out of the map: they're dark in KOVVBOJ and stay dark on the box. If
  every LED on a universe is outside the beam, the export refuses: the box
  wouldn't send that universe at all, and its controller would fall back
  to its own preset. The rig must be running, as it is while an output
  that carries it is on.

The export also says what a box won't show:

- gamma that differs from the box's. A box applies one gamma, `LED_GAMMA`
  (2.2, KOVVBOJ's default, unless set), to every LED. KOVVBOJ applies the
  output's gamma to segments and the rig, and none to the LED map. So set
  `LED_GAMMA` to match, and keep WLED's own realtime gamma off;
- the output's brightness and gain trims;
- white on RGBW LEDs that isn't KOVVBOJ's default: a box takes all of the
  white out of R, G and B (**MinSubtract** at 100 %), as KOVVBOJ does by
  default;
- LEDs that sit on different pixels of KOVVBOJ's picture but share one
  at the box's 320×180: they show one colour there. Spread the rig over
  more of the picture, or raise the box's `PIXELS_SIZE`;
- a canvas that isn't 16:9: the box draws at 320×180;
- an output that samples more than one picture, such as the master and a
  layer: a box shows one look across all of it.

### Send straight to a box

Under **Send to a box** in the same window, type the box's Tailscale name,
for example `kovvito-b.<tailnet>.ts.net`. Pick which output's map goes to
it, then click **Send**. KOVVBOJ uploads the ticked looks and that map over
the box's API, with the system's `curl`, and then reads the box's LED status
back. It tells you:

- if the box sends the other protocol (Art-Net or sACN), since the map's
  universes only mean the right thing in its own protocol;
- why a look isn't showing, if the box gives a reason.

Sending doesn't switch what's playing: choose the look on the box's LEDs
page. This computer must be on the box's tailnet.
