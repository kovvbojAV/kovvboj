/*{
    "DESCRIPTION": "Film look: log-exposure tone curve, base-reflection halation, physically shaped grain, exposure flicker and frame cadence. Every control at its neutral value is an exact passthrough.",
    "CREDIT": "KOVVBOJ",
    "ISFVSN": "2",
    "CATEGORIES": [ "Color" ],
    "INPUTS": [
        { "NAME": "inputImage", "TYPE": "image" },

        { "NAME": "contrast", "TYPE": "float", "DEFAULT": 1.2, "MIN": 0.5, "MAX": 2.0 },
        { "NAME": "fade", "TYPE": "float", "DEFAULT": 0.03, "MIN": 0.0, "MAX": 0.3 },
        { "NAME": "saturation", "TYPE": "float", "DEFAULT": 0.9, "MIN": 0.0, "MAX": 2.0 },

        { "NAME": "tealOrange", "TYPE": "float", "DEFAULT": 0.15, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "highlightRoll", "TYPE": "float", "DEFAULT": 0.5, "MIN": 0.0, "MAX": 1.0 },

        { "NAME": "gamma", "TYPE": "float", "DEFAULT": 1.0, "MIN": 0.5, "MAX": 2.0 },

        { "NAME": "grainAmount", "TYPE": "float", "DEFAULT": 0.08, "MIN": 0.0, "MAX": 0.3 },
        { "NAME": "grainSize", "TYPE": "float", "DEFAULT": 1.2, "MIN": 0.5, "MAX": 6.0 },
        { "NAME": "grainColor", "TYPE": "float", "DEFAULT": 0.5, "MIN": 0.0, "MAX": 1.0 },

        { "NAME": "chromaShift", "TYPE": "float", "DEFAULT": 0.001, "MIN": 0.0, "MAX": 0.01 },

        { "NAME": "sepiaAmount", "TYPE": "float", "DEFAULT": 0.0, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "posterizeFPS", "TYPE": "float", "DEFAULT": 0.0, "MIN": 0.0, "MAX": 60.0 },
        { "NAME": "flickerAmount", "TYPE": "float", "DEFAULT": 0.05, "MIN": 0.0, "MAX": 0.2 },

        { "NAME": "halationAmount", "TYPE": "float", "DEFAULT": 0.15, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "halationRadius", "TYPE": "float", "DEFAULT": 2.0, "MIN": 0.5, "MAX": 5.0 },

        { "NAME": "keepAlpha", "TYPE": "bool", "DEFAULT": true }
    ],
    "PASSES": [
        { "TARGET": "heldFrame", "PERSISTENT": true,
          "WIDTH": "$WIDTH*min($posterizeFPS*100.0,1.0)", "HEIGHT": "$HEIGHT*min($posterizeFPS*100.0,1.0)" },
        { "TARGET": "haloBright", "WIDTH": "floor($WIDTH*270.0/$HEIGHT)", "HEIGHT": "270" },
        { "TARGET": "haloH", "WIDTH": "floor($WIDTH*270.0/$HEIGHT)", "HEIGHT": "270" },
        { "TARGET": "haloV", "WIDTH": "floor($WIDTH*270.0/$HEIGHT)", "HEIGHT": "270" },
        {}
    ]
}*/

// Stages follow the photochemical chain:
//   lens (chromaShift) -> exposure (halation, flicker) -> negative/print curve
//   (contrast, highlightRoll, fade) -> print grain -> grade (saturation,
//   tealOrange, sepia, gamma).
//
// Units are frame-relative so the look holds from 720p to 4K:
//   grainSize      grain cell in pixels at 1080p (35mm ~1.2, 16mm ~2.5, S8 ~5)
//   halationRadius halo radius in % of frame height (~2.5 sigma)
//   chromaShift    R/B offset at the top/bottom edge, as a fraction of height
//   flickerAmount  peak exposure swing per film frame, in stops
//   posterizeFPS   >0 holds the image, grain and flicker at that frame rate
//
// Passes: 0 holds the frame (1x1 and free while posterizeFPS is 0), 1-3 build
// the halo in a fixed 270-line buffer (constant cost and reach at any output
// size), 4 composites at full res with 1-3 source taps + 1 halo tap.

const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);
const float HALO_LINES = 270.0;  // must match the halo PASSES HEIGHT
const float HALO_GAIN = 4.0;     // stands in for the range clipped out of an 8-bit frame
const float GRAIN_GAIN = 0.4;    // grainAmount 0.08 -> grain RMS 0.032 at the response peak

// PCG4D, Jarzynski & Olano, "Hash Functions for GPU Rendering", JCGT 2020.
// Integer-only, so unlike fract(sin(x)) it doesn't degrade as TIME grows.
uvec4 pcg4d(uvec4 v) {
    v = v * 1664525u + 1013904223u;
    v.x += v.y * v.w; v.y += v.z * v.x; v.z += v.x * v.y; v.w += v.y * v.z;
    v ^= v >> 16u;
    v.x += v.y * v.w; v.y += v.z * v.x; v.z += v.x * v.y; v.w += v.y * v.z;
    return v;
}

// Four uniforms in (0,1), never 0, so log() below is safe.
vec4 rand4(uvec4 v) {
    return (vec4(pcg4d(v) >> 8u) + 0.5) / 16777216.0;
}

// Four independent N(0,1) samples (Box-Muller on two pairs).
vec4 gauss4(uvec4 v) {
    vec4 u = rand4(v);
    vec2 r = sqrt(-2.0 * log(u.xz));
    vec2 a = 6.2831853 * u.yw;
    return vec4(r.x * cos(a.x), r.x * sin(a.x), r.y * cos(a.y), r.y * sin(a.y));
}

// Frame cadence on, and no frame boundary crossed since the last render.
bool holding() {
    return posterizeFPS > 0.0
        && floor(TIME * posterizeFPS) == floor((TIME - TIMEDELTA) * posterizeFPS);
}

// The source, held or live. A persistent target reads back last frame's copy
// in every pass, so each reader repeats the hold decision instead of reading
// what pass 0 just wrote, which keeps the image in sync. Alpha 0 means the hold
// buffer was just (re)allocated and is empty, so fall back to the live input.
vec4 tap(vec2 uv, bool hold) {
    if (hold) {
        vec4 h = IMG_NORM_PIXEL(heldFrame, uv);
        if (h.a > 0.0) return h;
    }
    return IMG_NORM_PIXEL(inputImage, uv);
}

vec3 haloTap(vec2 uv) {
    if (PASSINDEX == 2) return IMG_NORM_PIXEL(haloBright, uv).rgb;
    return IMG_NORM_PIXEL(haloH, uv).rgb;
}

// One axis of the halo Gaussian. Each pair of texels shares one bilinear tap
// at their weighted centre, so 17 taps cover +-16 texels (~3 sigma at max).
vec3 blur1d(vec2 uv, vec2 texel) {
    float sigma = halationRadius * 0.01 * HALO_LINES / 2.5;
    float k = -0.5 / (sigma * sigma);
    vec3 sum = haloTap(uv);
    float wsum = 1.0;
    for (int i = 1; i <= 8; i++) {
        float a = float(2 * i - 1);
        float b = float(2 * i);
        float wa = exp(k * a * a);
        float wb = exp(k * b * b);
        float w = max(wa + wb, 1e-20);
        vec2 o = texel * ((a * wa + b * wb) / w);
        sum += w * (haloTap(uv + o) + haloTap(uv - o));
        wsum += 2.0 * w;
    }
    return sum / wsum;
}

void main() {
    vec2 uv = isf_FragNormCoord;
    bool hold = holding();

    if (PASSINDEX == 0) {
        vec4 c = tap(uv, hold);
        gl_FragColor = vec4(c.rgb, max(c.a, 1.0 / 255.0));
        return;
    }

    if (PASSINDEX == 1) {
        // Box-downsample to the halo buffer. The tap grid scales with the
        // output size so small lights don't shimmer as they move.
        // ponytail: capped at 4x4 bilinear taps (exact box up to 8x, i.e. 4K);
        // above that it undersamples, so add a 2x pre-pass if 8K ever matters.
        vec2 srcSize = vec2(IMG_SIZE(inputImage));
        vec2 ratio = srcSize / RENDERSIZE;
        int n = int(clamp(ceil(ratio.y * 0.5), 1.0, 4.0));
        vec3 acc = vec3(0.0);
        for (int y = 0; y < n; y++) {
            for (int x = 0; x < n; x++) {
                vec2 o = ((vec2(x, y) + 0.5) / float(n) - 0.5) * ratio / srcSize;
                vec3 c = tap(uv + o, hold).rgb;
                // ponytail: real halation is linear in exposure. An 8-bit frame
                // has clipped its lights to 1.0, so a knee near white stands in
                // for their missing range. Drop the knee if the input goes HDR.
                acc += pow(c, vec3(2.2)) * smoothstep(0.6, 1.0, dot(c, LUMA));
            }
        }
        gl_FragColor = vec4(acc / float(n * n), 1.0);
        return;
    }

    if (PASSINDEX == 2) {
        gl_FragColor = vec4(blur1d(uv, vec2(1.0 / RENDERSIZE.x, 0.0)), 1.0);
        return;
    }

    if (PASSINDEX == 3) {
        gl_FragColor = vec4(blur1d(uv, vec2(0.0, 1.0 / RENDERSIZE.y)), 1.0);
        return;
    }

    // Lens: lateral chromatic aberration. R and B are magnified apart, so the
    // fringe grows with distance from centre and is zero in the middle.
    vec4 c = tap(uv, hold);
    if (chromaShift > 0.0) {
        vec2 d = (uv - 0.5) * (2.0 * chromaShift);
        c.r = tap(uv + d, hold).r;
        c.b = tap(uv - d, hold).b;
    }

    // ponytail: 2.2 power, not the piecewise sRGB curve. It inverts exactly,
    // which keeps neutral settings a true passthrough.
    vec3 lin = pow(max(c.rgb, 0.0), vec3(2.2));

    // Exposure. Halation: light crosses the emulsion, reflects off the film
    // base and re-exposes the bottom, red-sensitive layer first (a little
    // green), giving the red-orange glow around lights. An evenly lit area
    // gets back what it spills, and the stock's grey balance is calibrated
    // with that in place, so only the spill past an edge shows: the excess of
    // the blurred highlights over this pixel's own.
    if (halationAmount > 0.0) {
        vec3 own = lin * smoothstep(0.6, 1.0, dot(c.rgb, LUMA));  // same knee as pass 1
        vec3 h = max(IMG_NORM_PIXEL(haloV, uv).rgb - own, 0.0);
        lin += halationAmount * HALO_GAIN * vec3(h.r, 0.1 * h.g, 0.0);
    }
    // Flicker: shutter/printer-light exposure wobble, one value per film frame.
    float rate = posterizeFPS > 0.0 ? posterizeFPS : 24.0;
    uint tick = uint(floor(TIME * rate));
    lin *= exp2(flickerAmount * (2.0 * rand4(uvec4(tick, 0xF11Cu, 7u, 3u)).x - 1.0));

    // Negative/print curve. Contrast is the slope in log exposure about 18%
    // grey (film gamma). The shoulder is linear below the knee, then rolls
    // exponentially into 1.0 per channel, desaturating highlights as film does.
    lin = 0.18 * pow(lin / 0.18, vec3(contrast));
    float knee = 1.0 - 0.75 * highlightRoll;
    float span = max(1.0 - knee, 1e-4);
    lin = min(lin, vec3(knee)) + span * (1.0 - exp(-max(lin - knee, 0.0) / span));
    vec3 v = pow(lin, vec3(1.0 / 2.2));
    v = fade + (1.0 - fade) * v;  // matte blacks: the print never reaches Dmax

    // Grain. Physically a Boolean model of random grains (Newson et al. 2017);
    // below ~2px per grain its filtered output is Gaussian with tone-dependent
    // variance (Zhang et al. 2023). For transmittance T, Var ~ T^2 * -ln T
    // (Selwyn: sigma_D ~ sqrt(D)), which in display space is
    // sigma(v) ~ v * sqrt(-ln v): zero at black and white, peak at v = e^-0.5.
    if (grainAmount > 0.0) {
        uint seed = posterizeFPS > 0.0 ? uint(floor(TIME * posterizeFPS)) : uint(FRAMEINDEX);
        // A fresh lattice each frame (random rotation and offset) hides the grid.
        vec4 fr = rand4(uvec4(seed, 0x5EEDu, 1u, 2u));
        float ang = 6.2831853 * fr.x;
        mat2 rot = mat2(cos(ang), sin(ang), -sin(ang), cos(ang));
        vec2 p = rot * (uv * RENDERSIZE) / (grainSize * RENDERSIZE.y / 1080.0) + fr.yz * 4096.0;
        vec2 cell = floor(p);
        vec2 f = p - cell;
        uvec2 ci = uvec2(ivec2(cell));
        // Normalised bilinear blend of 4 lattice Gaussians: stays N(0,1)
        // everywhere and acts as the model's low-pass (enlarger/scan) filter.
        // ponytail: one octave, so very large grainSize reads soft rather than
        // clumpy. Add a coarser second octave if Super 8 needs visible clumps.
        vec4 w = vec4((1.0 - f.x) * (1.0 - f.y), f.x * (1.0 - f.y), (1.0 - f.x) * f.y, f.x * f.y);
        vec4 n = w.x * gauss4(uvec4(ci, seed, 0u))
               + w.y * gauss4(uvec4(ci + uvec2(1u, 0u), seed, 0u))
               + w.z * gauss4(uvec4(ci + uvec2(0u, 1u), seed, 0u))
               + w.w * gauss4(uvec4(ci + uvec2(1u, 1u), seed, 0u));
        n *= inversesqrt(dot(w, w));
        // A shared component plus one per dye layer: 0 = B&W stock, 1 = independent layers.
        vec3 g = sqrt(1.0 - grainColor) * n.x + sqrt(grainColor) * n.yzw;
        vec3 vc = clamp(v, 1e-6, 1.0);
        vec3 resp = vc * sqrt(-log(vc)) / 0.42888;  // 1.0 at the peak
        v += grainAmount * GRAIN_GAIN * resp * g;
    }

    // Grade (the telecine/DI stage, after the film).
    float l = dot(v, LUMA);
    v = l + saturation * (v - l);
    // Shadows teal, highlights orange; normalised to unit luma so it tints without darkening.
    vec3 grade = mix(vec3(0.0, 0.6, 0.7), vec3(1.0, 0.5, 0.2), clamp(l, 0.0, 1.0));
    v *= mix(vec3(1.0), grade / dot(grade, LUMA), tealOrange);
    vec3 sepia = vec3(
        dot(v, vec3(0.393, 0.769, 0.189)),
        dot(v, vec3(0.349, 0.686, 0.168)),
        dot(v, vec3(0.272, 0.534, 0.131))
    );
    v = mix(v, sepia, sepiaAmount);
    v = pow(clamp(v, 0.0, 1.0), vec3(gamma));

    gl_FragColor = vec4(v, keepAlpha ? c.a : 1.0);
}
