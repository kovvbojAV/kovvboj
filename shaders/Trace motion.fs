/*{
    "DESCRIPTION": "Trace motion: whatever moves leaves a fading trail, coloured by the direction it moved and laid down as Bayer-dithered marks (or smooth ink, or the picture itself). Still areas stay dark.",
    "CREDIT": "KOVVBOJ (original; look inspired by Ladybug's Trace Motion)",
    "ISFVSN": "2",
    "CATEGORIES": [ "Stylize" ],
    "INPUTS": [
        { "NAME": "inputImage", "TYPE": "image" },

        { "NAME": "sensitivity", "LABEL": "Sensitivity", "TYPE": "float", "DEFAULT": 0.75, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "noiseFloor", "LABEL": "Noise floor", "TYPE": "float", "DEFAULT": 0.04, "MIN": 0.0, "MAX": 0.3 },
        { "NAME": "trail", "LABEL": "Trail", "TYPE": "float", "DEFAULT": 1.1, "MIN": 0.05, "MAX": 6.0 },
        { "NAME": "colourAmount", "LABEL": "Colour", "TYPE": "float", "DEFAULT": 1.0, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "material", "LABEL": "Material", "TYPE": "long", "DEFAULT": 1,
          "VALUES": [ 0, 1, 2 ], "LABELS": [ "Smooth ink", "Bayer dither", "Source" ] },
        { "NAME": "markSize", "LABEL": "Mark size", "TYPE": "float", "DEFAULT": 9.0, "MIN": 2.0, "MAX": 36.0 },
        { "NAME": "fill", "LABEL": "Fill", "TYPE": "float", "DEFAULT": 1.0, "MIN": 0.4, "MAX": 3.0 },

        { "NAME": "ink", "LABEL": "Ink", "TYPE": "color", "DEFAULT": [ 0.114, 0.306, 0.847, 1.0 ] },
        { "NAME": "paper", "LABEL": "Paper", "TYPE": "color", "DEFAULT": [ 0.957, 0.949, 0.918, 1.0 ] },
        { "NAME": "background", "LABEL": "Background", "TYPE": "long", "DEFAULT": 0,
          "VALUES": [ 0, 1, 2 ], "LABELS": [ "Black", "Source", "Paper" ] },
        { "NAME": "quality", "LABEL": "Quality", "TYPE": "long", "DEFAULT": 1,
          "VALUES": [ 0, 1, 2 ], "LABELS": [ "Low", "Medium", "High" ] }
    ],
    "PASSES": [
        { "TARGET": "motion",
          "WIDTH": "floor($WIDTH*($quality+2.0)/4.0)", "HEIGHT": "floor($HEIGHT*($quality+2.0)/4.0)" },
        { "TARGET": "trailBuf", "PERSISTENT": true,
          "WIDTH": "floor($WIDTH*($quality+2.0)/4.0)", "HEIGHT": "floor($HEIGHT*($quality+2.0)/4.0)" },
        { "TARGET": "prevLuma", "PERSISTENT": true,
          "WIDTH": "floor($WIDTH*($quality+2.0)/4.0)", "HEIGHT": "floor($HEIGHT*($quality+2.0)/4.0)" },
        {}
    ]
}*/

// The analysis runs in buffers at 50/75/100% of the output, by Quality.
//
//   0 motion   (this frame) compare the picture with last frame's (prevLuma):
//              how much it changed (temporal difference over the noise floor)
//              and which way it moved (normal flow: -dI/dt * grad I / |grad I|^2,
//              the crude one-pass estimate; it only sees motion across edges).
//              Fold that into last frame's trail, which fades over `trail`
//              seconds. rgb = the mark's direction colour, a = its strength.
//   1 trailBuf (persistent) a copy of `motion`, kept for next frame. A
//              persistent target reads back last frame's copy in every pass,
//              so pass 3 reads the temporary instead and stays current.
//   2 prevLuma (persistent) this frame's luma, for next frame's difference.
//   3          draw: background, then the trail as smooth ink, 8x8 Bayer-
//              dithered marks (half of `markSize` each, so a mark size spans
//              a 2x2 of them), or the picture itself.
//
// Sizes are pixels at 1080p and scale with the output.

const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);

// Luma softened over a 2x2 bilinear footprint, so sensor grain counts less.
// Passes 0 and 2 must read it identically, or still areas never cancel.
float lumaAt(vec2 uv, vec2 texel) {
    vec3 c = IMG_NORM_PIXEL(inputImage, uv + texel * vec2(0.25, 0.25)).rgb
           + IMG_NORM_PIXEL(inputImage, uv + texel * vec2(-0.25, -0.25)).rgb;
    return dot(c * 0.5, LUMA);
}

vec3 hue(float h) {
    return clamp(abs(fract(h + vec3(0.0, 2.0 / 3.0, 1.0 / 3.0)) * 6.0 - 3.0) - 1.0, 0.0, 1.0);
}

// This frame's motion at `uv`: xy = direction scaled by strength, z =
// strength (0..1). Nothing until there is a last frame to compare with: an
// empty prevLuma (alpha 0, just allocated) would light the whole frame.
vec3 motionAt(vec2 uv, vec2 texel) {
    vec4 prev = IMG_NORM_PIXEL(prevLuma, uv);
    if (prev.a == 0.0) return vec3(0.0);
    float dt = lumaAt(uv, texel) - prev.r;
    float gx = lumaAt(uv + vec2(texel.x, 0.0), texel) - lumaAt(uv - vec2(texel.x, 0.0), texel);
    float gy = lumaAt(uv + vec2(0.0, texel.y), texel) - lumaAt(uv - vec2(0.0, texel.y), texel);
    vec2 grad = vec2(gx, gy) * 0.5;
    vec2 v = -dt * grad / (dot(grad, grad) + 1e-4);
    float strength = smoothstep(noiseFloor, noiseFloor + 0.08, abs(dt)) * sensitivity;
    return vec3(normalize(v + 1e-6) * strength, strength);
}

float bayer8(ivec2 p) {
    int x = p.x & 7, y = p.y & 7, xy = x ^ y;
    int v = ((xy & 1) << 5) | ((y & 1) << 4) | ((xy & 2) << 2) | ((y & 2) << 1) | ((xy & 4) >> 1) | ((y & 4) >> 2);
    return (float(v) + 0.5) / 64.0;
}

void main() {
    vec2 uv = isf_FragNormCoord;
    vec2 texel = 1.0 / RENDERSIZE;

    if (PASSINDEX == 0) {
        // Strength is the strongest mark here or a neighbour, which thickens
        // thin edge motion into a trail; direction is their strength-weighted
        // average, which keeps the colour from flickering pixel to pixel.
        // Quality sets the reach (none, a cross, a 3x3).
        vec3 m = motionAt(uv, texel);
        vec2 dir = m.xy;
        float strength = m.z;
        if (quality > 0) {
            for (int j = -1; j <= 1; j++) {
                for (int i = -1; i <= 1; i++) {
                    if ((i == 0 && j == 0) || (quality == 1 && i != 0 && j != 0)) continue;
                    vec3 n = motionAt(uv + vec2(i, j) * texel * 1.5, texel);
                    dir += n.xy;
                    strength = max(strength, n.z * 0.85);
                }
            }
        }
        // Fold into last frame's trail, which has faded meanwhile. Alpha 0
        // also covers the first frame after the buffer is (re)allocated. A
        // fresh mark takes its own colour, blended with what's left of the old.
        vec4 old = IMG_NORM_PIXEL(trailBuf, uv);
        old.a *= exp(-TIMEDELTA / max(trail, 1e-3));
        if (strength > old.a) {
            vec3 c = length(dir) > 1e-3 ? hue(atan(dir.y, dir.x) / 6.2831853 + 0.5) : ink.rgb;
            gl_FragColor = vec4(mix(c, old.rgb, old.a / strength * 0.5), strength);
        } else {
            gl_FragColor = old;
        }
        return;
    }
    if (PASSINDEX == 1) {
        gl_FragColor = IMG_NORM_PIXEL(motion, uv);
        return;
    }
    if (PASSINDEX == 2) {
        gl_FragColor = vec4(vec3(lumaAt(uv, texel)), 1.0);
        return;
    }

    vec3 src = IMG_NORM_PIXEL(inputImage, uv).rgb;
    vec3 bg = background == 1 ? src * 0.35 : (background == 2 ? paper.rgb : vec3(0.0));
    vec2 px = uv * RENDERSIZE;
    float k = RENDERSIZE.y / 1080.0;

    if (material == 1) {
        // Bayer: the frame is a grid of marks, each lit when the trail under
        // its centre beats its threshold in an 8x8 ordered dither. Lit marks
        // are whole cells, so a strong trail reads as solid colour and a weak
        // one as a sparse scatter.
        float s = markSize * 0.5 * k;
        vec2 cell = floor(px / s);
        vec4 t = IMG_NORM_PIXEL(motion, (cell + 0.5) * s / RENDERSIZE);
        float amount = clamp(t.a * fill, 0.0, 1.0);
        vec3 c = mix(ink.rgb, t.rgb, colourAmount);
        gl_FragColor = vec4(mix(bg, c, step(bayer8(ivec2(cell)), amount)), 1.0);
        return;
    }

    vec4 t = IMG_NORM_PIXEL(motion, uv);
    float amount = clamp(t.a * fill, 0.0, 1.0);
    vec3 c = material == 2 ? src : mix(ink.rgb, t.rgb, colourAmount);
    gl_FragColor = vec4(mix(bg, c, amount), 1.0);
}
