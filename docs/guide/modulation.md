# Modulation

Almost every control in KOVVBOJ is a **parameter**: layer and deck opacity,
the crossfader, the master dimmer, the TAKE time, and every effect control. A
parameter has a base value (where you set the fader). On top of that, any
number of sources can move it:

- **LFOs**: sine, triangle, ramp, saw, and square oscillators, free-running or
  locked to the tempo.
- **Audio**: eight frequency bands of the audio input, from Sub Bass up to
  Presence.
- **Hits and levels**: the beat tracker's view of the music. A *hit* fires on
  each kick, snare, hat or bass note, or on each beat or bar. A *level* follows
  one instrument's loudness.
- **MIDI**: a knob, fader, or pad on a controller.
- **OSC** and the **web API**, from other software. See [Control](control.md).

Sources add together. An LFO and an audio band on the same control both move
it, and that's on purpose.

## Map modes

The fastest way to wire things up is with the two map modes at the right of the
top bar: **MOD** and **MIDI**. Switch one on, and every control you can map
gets an outline.

A third button beside them, **OSC**, outlines the same controls but copies a
control's OSC address when you click it. See
[Control → OSC](control.md#copying-an-address).

### MOD: LFOs and audio

![MOD map mode: mappable controls outlined in pink, and the Modulate Master Dim popup listing New LFO, the eight audio bands, and an existing LFO.](img/mod-map.png)

1. Click **MOD** in the top bar. Mappable controls are outlined in pink.
2. Click a control. A popup opens, titled after the control, for example
   **Modulate Master Dim**.
3. Choose a source:
   - **+ New LFO** makes a new LFO and binds it.
   - **+ Audio · *band*** binds one of the eight bands: Sub Bass, Bass,
     Low Mid, Mid, High Mid, High, Very High, or Presence.
   - **+ Hit · Kick**, **Snare**, **Hats**, **Bass**, **Beat** or **Bar** binds a
     trigger that fires on each one: the control jumps for a moment, then
     drops back. Use a hit for anything that should fire, like flashing a
     layer on every kick. **Bass** hits need the **Onset model** on (see
     below), and **Bar** fires only with the audio tracker as the tempo
     source, once it's sure of the beat.
   - **+ Level · *instrument*** binds that instrument's loudness, smoothed like
     a band. A level never fires: in a busy mix it rarely drops to nothing.
   - Under **Existing**, **+** binds a source you've already made, so one LFO
     can move several controls in step.
4. **Driving this** lists everything already bound to the control, and each
   source's chip lights with its live value. **✖** unbinds that source.
5. Click **MOD** again to leave map mode.

Tune an LFO's shape, rate, depth, and tempo division in **View → Modulation**,
and a hit's **Hold** (how long it stays up) and **Min gap** (the least time
between two) there too. A hit that lands while the last is still held
presses again: the control drops for 40 ms and comes back, so an envelope
re-attacks on every hit. Set the audio input and gain in **View → Audio**.

### MIDI: controller learn

1. Click **MIDI** in the top bar. Mappable controls are outlined in purple.
2. Click a control. It turns orange, which means it's armed.
3. Move a knob, fader, or pad on your controller. The control is bound to it.
4. Click **MIDI** again to leave map mode.

Choose MIDI devices and review or remove bindings in **View → MIDI**.

## Tempo

The top bar shows the current **BPM**. Tempo-synced LFOs, clips, and text
animations all lock to it. It can come from:

- **Ableton Link**: share tempo and phase with Live and other Link apps on the
  network (with the `link` feature).
- **Pro DJ Link**: follow Pioneer CDJs and mixers (with the `prodj` feature).
- **The audio input**: beat detection. This is the default, and it needs
  nothing extra. Clips with **Sync** on, text animations and **Beat-Sync**
  crossfades follow the tracker's tempo, so they play at half or double
  speed if it reads the music that way: **×2** and **÷2** fix it.
- **Tap tempo**: the tap button in **View → Audio**.

Pick the source in **View → Audio**, which also holds the sync settings.

### When the beat tracker gets it wrong

**View → Audio → Tempo & Sync** steers the audio beat tracker:

- The **BPM** turns green once the tracker is sure enough for LFOs to lock to
  its beat, and amber while it's still finding it.
- **×2** and **÷2** move the tempo up or down an octave, for a track it reads
  at half or double speed.
- **SYNC** puts the beat now, and **1** makes the nearest beat the downbeat.
  Tap **TAP** once on the beat to move the beat onto your tap.
- **LOCK** holds the tempo through breakdowns and silence until you click it
  again.
- **Beat model** has the tracker follow the learned model instead of the
  frequency bands. It's off by default.
- All of these can be learned to a MIDI pad in **MIDI** map mode, and reached
  over OSC and the web remote.

**Beat & Sources** shows the beat, the bar, and each instrument's level and
hits. Its **Onset model** switch finds the hits with the learned model: the
plain frequency bands also fire on bass notes and vocals, and only the model
finds **Bass** hits. It needs a healthy input level. It's on for a new
install. If you used KOVVBOJ before this version, it starts off: switch it on
there.

## More detail

The engine guide goes deeper into
[LFOs](https://bluejaylouche.github.io/rustjay-engine/modulation/lfo.html),
[stems and triggers](https://bluejaylouche.github.io/rustjay-engine/modulation/index.html#stems-and-triggers-in-the-modulation-tab),
[audio routing](https://bluejaylouche.github.io/rustjay-engine/modulation/routing.html),
and [tempo sync](https://bluejaylouche.github.io/rustjay-engine/modulation/tempo-sync.html).
