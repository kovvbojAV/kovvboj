/*{
    "DESCRIPTION": "Contour map: the picture read as terrain and drawn as a dark survey map: smooth elevation lines with ticks, small elevation labels in a faint field of characters, glowing marker boxes, and a few red hotspots.",
    "CREDIT": "KOVVBOJ (original; look inspired by Ladybug's Contour Map)",
    "ISFVSN": "2",
    "CATEGORIES": [ "Stylize", "Generator" ],
    "INPUTS": [
        { "NAME": "inputImage", "TYPE": "image" },

        { "NAME": "detail", "LABEL": "Detail", "TYPE": "float", "DEFAULT": 6.0, "MIN": 2.0, "MAX": 40.0 },
        { "NAME": "smoothing", "LABEL": "Smoothing", "TYPE": "float", "DEFAULT": 5.0, "MIN": 0.5, "MAX": 8.0 },
        { "NAME": "lines", "LABEL": "Lines", "TYPE": "float", "DEFAULT": 14.0, "MIN": 2.0, "MAX": 60.0 },
        { "NAME": "lineWidth", "LABEL": "Line width", "TYPE": "float", "DEFAULT": 1.1, "MIN": 0.3, "MAX": 4.0 },
        { "NAME": "labels", "LABEL": "Elevation labels", "TYPE": "float", "DEFAULT": 0.35, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "ticks", "LABEL": "Ticks", "TYPE": "float", "DEFAULT": 0.1, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "boxes", "LABEL": "Boxes", "TYPE": "float", "DEFAULT": 0.3, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "heroes", "LABEL": "Hotspots", "TYPE": "float", "DEFAULT": 0.5, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "glow", "LABEL": "Glow", "TYPE": "float", "DEFAULT": 0.9, "MIN": 0.0, "MAX": 2.0 },

        { "NAME": "ink", "LABEL": "Ink", "TYPE": "color", "DEFAULT": [ 0.78, 0.78, 0.76, 1.0 ] },
        { "NAME": "accent", "LABEL": "Accent", "TYPE": "color", "DEFAULT": [ 0.937, 0.157, 0.176, 1.0 ] },
        { "NAME": "background", "LABEL": "Background", "TYPE": "color", "DEFAULT": [ 0.11, 0.11, 0.118, 1.0 ] },
        { "NAME": "quality", "LABEL": "Quality", "TYPE": "long", "DEFAULT": 1,
          "VALUES": [ 0, 1, 2 ], "LABELS": [ "Low", "Medium", "High" ] }
    ],
    "PASSES": [
        { "TARGET": "terrainH",
          "WIDTH": "floor($WIDTH*2.5/($detail*(4.0-1.5*$quality)))",
          "HEIGHT": "floor($HEIGHT*2.5/($detail*(4.0-1.5*$quality)))" },
        { "TARGET": "terrainV",
          "WIDTH": "floor($WIDTH*2.5/($detail*(4.0-1.5*$quality)))",
          "HEIGHT": "floor($HEIGHT*2.5/($detail*(4.0-1.5*$quality)))" },
        {}
    ]
}*/

// Passes 0-1 read the picture's luma onto a coarse grid (one texel per
// `detail` pixels at Medium; Low is coarser, High finer) and blur it by
// `smoothing` texels, so the terrain follows the picture's big shapes, not its
// texture. Pass 2 draws everything from that terrain plus hashed grids:
//   lines   - evenly spaced elevation lines, `lines` across the full range
//   ticks   - short marks across a line, in a sparse scatter
//   labels  - a few bright characters (elevation digits or symbols) in a
//             faint field of random ones, some in the accent colour
//   boxes   - small glowing white bars; hotspots - soft red glows
//
// Characters are drawn from line segments (7-segment digits and a few
// symbols), not a font. Sizes are pixels at 1080p and scale with the output.

const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);
const vec2 GLYPH = vec2(10.0, 14.0);  // glyph cell, px at 1080p
const vec2 BLOCK = vec2(8.0, 6.0);    // label block, in glyph cells
const float MARK = 128.0;             // box/hotspot grid, px at 1080p

uvec3 pcg3d(uvec3 v) {
    v = v * 1664525u + 1013904223u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    v ^= v >> 16u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    return v;
}
vec3 hash3(vec2 p, uint seed) {
    return vec3(pcg3d(uvec3(ivec2(floor(p)), seed)) >> 8u) / 16777216.0;
}

// The terrain buffers are 8-bit, and 256 steps stair-step the lines, so each
// value is split across two channels: h = r + g / 255. Decoding is linear, so
// bilinear filtering of the two channels still interpolates h correctly.
vec4 encode(float h) {
    float hi = floor(clamp(h, 0.0, 1.0) * 255.0) / 255.0;
    return vec4(hi, (h - hi) * 255.0, 0.0, 1.0);
}
float decode(vec4 c) { return c.r + c.g / 255.0; }

float blurTap(vec2 uv) {
    if (PASSINDEX == 1) return decode(IMG_NORM_PIXEL(terrainH, uv));
    // Pass 0 reads the full-size picture into a coarse texel: average a 3x3
    // grid of bilinear taps over the texel's footprint, so fine detail
    // (windows, text) averages out instead of aliasing into ripples.
    vec2 foot = 1.0 / RENDERSIZE;
    float sum = 0.0;
    for (int j = -1; j <= 1; j++)
        for (int i = -1; i <= 1; i++)
            sum += dot(IMG_NORM_PIXEL(inputImage, uv + vec2(i, j) * foot / 3.0).rgb, LUMA);
    return sum / 9.0;
}

// One axis of the blur, in this pass's texels; 9 bilinear taps cover +-16.
float blur1d(vec2 uv, vec2 texel) {
    float sigma = smoothing * 1.6;
    float k = -0.5 / (sigma * sigma);
    float sum = blurTap(uv), wsum = 1.0;
    for (int i = 1; i <= 8; i++) {
        float a = float(2 * i - 1), b = float(2 * i);
        float wa = exp(k * a * a), wb = exp(k * b * b);
        float w = wa + wb;
        if (w < 1e-4) break;
        vec2 o = texel * ((a * wa + b * wb) / w);
        sum += w * (blurTap(uv + o) + blurTap(uv - o));
        wsum += 2.0 * w;
    }
    return sum / wsum;
}

// The terrain at output pixel `px`, cubic B-spline filtered (four bilinear
// taps). Plain bilinear has a kink at every coarse texel, and lines drawn
// through it zigzag where they run dense.
float terrain(vec2 px) {
    vec2 size = RENDERSIZE * 2.5 / (detail * (4.0 - 1.5 * float(quality)));
    vec2 t = clamp(px / RENDERSIZE, 0.0, 1.0) * size - 0.5;
    vec2 f = fract(t), i = floor(t);
    vec2 f2 = f * f, f3 = f2 * f;
    vec2 w0 = (1.0 - 3.0 * f + 3.0 * f2 - f3) / 6.0;
    vec2 w1 = (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0;
    vec2 w2 = (1.0 + 3.0 * f + 3.0 * f2 - 3.0 * f3) / 6.0;
    vec2 w3 = f3 / 6.0;
    vec2 g0 = w0 + w1, g1 = w2 + w3;
    vec2 h0 = (i - 0.5 + w1 / g0) / size, h1 = (i + 1.5 + w3 / g1) / size;
    return g0.y * (g0.x * decode(IMG_NORM_PIXEL(terrainV, vec2(h0.x, h0.y)))
                 + g1.x * decode(IMG_NORM_PIXEL(terrainV, vec2(h1.x, h0.y))))
         + g1.y * (g0.x * decode(IMG_NORM_PIXEL(terrainV, vec2(h0.x, h1.y)))
                 + g1.x * decode(IMG_NORM_PIXEL(terrainV, vec2(h1.x, h1.y))));
}

float sdSeg(vec2 p, vec2 a, vec2 b) {
    vec2 pa = p - a, ba = b - a;
    return length(pa - ba * clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0));
}

// Distance (px) to glyph `n` at `p` (px from the glyph cell's centre).
// 0-9 are 7-segment digits; 10-15 are x > < + # ^.
float glyph(int n, vec2 p, float k) {
    vec2 s = vec2(3.0, 5.0) * k;  // half extents of the drawn character
    float d = 1e3;
    if (n < 10) {
        const int SEGS[10] = int[10](63, 6, 91, 79, 102, 109, 125, 7, 127, 111);
        int m = SEGS[n];
        vec2 tl = vec2(-s.x, s.y), tr = s, ml = vec2(-s.x, 0.0), mr = vec2(s.x, 0.0);
        vec2 bl = -s, br = vec2(s.x, -s.y);
        if ((m & 1) != 0) d = min(d, sdSeg(p, tl, tr));
        if ((m & 2) != 0) d = min(d, sdSeg(p, tr, mr));
        if ((m & 4) != 0) d = min(d, sdSeg(p, mr, br));
        if ((m & 8) != 0) d = min(d, sdSeg(p, bl, br));
        if ((m & 16) != 0) d = min(d, sdSeg(p, ml, bl));
        if ((m & 32) != 0) d = min(d, sdSeg(p, tl, ml));
        if ((m & 64) != 0) d = min(d, sdSeg(p, ml, mr));
        return d;
    }
    vec2 h = s * vec2(1.0, 0.6);
    if (n == 10) return min(sdSeg(p, -h, h), sdSeg(p, vec2(-h.x, h.y), vec2(h.x, -h.y)));
    if (n == 11) return min(sdSeg(p, vec2(-h.x, h.y), vec2(h.x, 0.0)), sdSeg(p, vec2(-h.x, -h.y), vec2(h.x, 0.0)));
    if (n == 12) return min(sdSeg(p, vec2(h.x, h.y), vec2(-h.x, 0.0)), sdSeg(p, vec2(h.x, -h.y), vec2(-h.x, 0.0)));
    if (n == 13) return min(sdSeg(p, vec2(-h.x, 0.0), vec2(h.x, 0.0)), sdSeg(p, vec2(0.0, -h.y), vec2(0.0, h.y)));
    if (n == 14) return min(min(sdSeg(p, vec2(-h.x, 0.3 * h.y), vec2(h.x, 0.3 * h.y)), sdSeg(p, vec2(-h.x, -0.3 * h.y), vec2(h.x, -0.3 * h.y))),
                            min(sdSeg(p, vec2(-0.3 * h.x, -h.y), vec2(-0.3 * h.x, h.y)), sdSeg(p, vec2(0.3 * h.x, -h.y), vec2(0.3 * h.x, h.y))));
    return min(sdSeg(p, vec2(-h.x, -0.2 * h.y), vec2(0.0, 0.6 * h.y)), sdSeg(p, vec2(h.x, -0.2 * h.y), vec2(0.0, 0.6 * h.y)));
}

void main() {
    vec2 uv = isf_FragNormCoord;
    if (PASSINDEX == 0) {
        gl_FragColor = encode(blur1d(uv, vec2(1.0 / RENDERSIZE.x, 0.0)));
        return;
    }
    if (PASSINDEX == 1) {
        gl_FragColor = encode(blur1d(uv, vec2(0.0, 1.0 / RENDERSIZE.y)));
        return;
    }

    vec2 px = uv * RENDERSIZE;
    float k = RENDERSIZE.y / 1080.0;
    vec3 col = background.rgb;
    vec3 halo = vec3(0.0);

    // Elevation lines.
    float h = terrain(px);
    float level = h * lines;
    float dist = abs(fract(level + 0.5) - 0.5) / max(fwidth(level), 1e-5);
    float halfW = 0.5 * lineWidth * k;
    col = mix(col, ink.rgb, 0.75 * (1.0 - smoothstep(halfW - 0.5, halfW + 0.5, dist)));

    // Glyph grid: ticks and labels.
    vec2 gsize = GLYPH * k;
    vec2 gc = floor(px / gsize);
    vec2 centre = (gc + 0.5) * gsize;
    vec2 p = px - centre;
    float stroke = 0.55 * max(k, 1.0);

    if (hash3(gc, 21u).x < ticks * 0.5) {
        // A short mark across the nearest line, through the cell centre.
        float e = 1.5 * k;
        vec2 grad = vec2(terrain(centre + vec2(e, 0.0)) - terrain(centre - vec2(e, 0.0)),
                         terrain(centre + vec2(0.0, e)) - terrain(centre - vec2(0.0, e))) * lines / (2.0 * e);
        float lc = terrain(centre) * lines;
        float g = length(grad);
        if (g > 1e-4) {
            vec2 dir = grad / g;
            vec2 onLine = dir * (floor(lc + 0.5) - lc) / g;
            if (length(onLine) < 0.5 * gsize.y) {
                float t = sdSeg(p, onLine - dir * 3.0 * k, onLine + dir * 3.0 * k);
                col = mix(col, ink.rgb, 0.75 * (1.0 - smoothstep(stroke - 0.5, stroke + 0.5, t)));
            }
        }
    }

    vec2 block = floor(gc / BLOCK);
    vec3 lh = hash3(block, 31u);
    if (lh.x < labels * 0.6) {
        vec2 anchor = block * BLOCK + floor(lh.yz * (BLOCK - vec2(3.0, 2.0))) + vec2(0.0, 1.0);
        vec3 lh2 = hash3(block, 32u);
        float len = 1.0 + floor(lh2.x * 3.0);
        vec2 rel = gc - anchor;
        bool accentLabel = lh2.y < 0.25;
        vec3 lc = accentLabel ? accent.rgb : ink.rgb;
        int n = -1;
        float a = 0.0;
        if (rel.y == 0.0 && rel.x >= 0.0 && rel.x < len) {
            // Digits of the elevation at the anchor, or a run of symbols.
            if (lh2.z < 0.6) {
                int e = int(terrain((anchor + 0.5) * gsize) * 99.0);
                int digit = rel.x == len - 1.0 ? e % 10 : (e / 10) % 10;
                n = len == 1.0 ? e % 10 : digit;
            } else {
                n = 10 + int(hash3(gc, 33u).x * 6.0);
            }
            a = 0.9;
        } else if (abs(rel.y) <= 1.0 && rel.x >= -2.0 && rel.x < len + 2.0) {
            // The faint field of characters around a label.
            vec3 fh = hash3(gc, 34u);
            if (fh.x < 0.6) { n = int(fh.y * 16.0); a = 0.12; }
        }
        if (n >= 0) {
            float gd = glyph(n, p, k);
            col = mix(col, lc, a * (1.0 - smoothstep(stroke - 0.5, stroke + 0.5, gd)));
        }
    }

    // Boxes and hotspots: look in this mark cell and its neighbours, since the
    // glow spills over.
    vec2 msize = vec2(MARK * k);
    vec2 mc = floor(px / msize);
    for (int j = -1; j <= 1; j++) {
        for (int i = -1; i <= 1; i++) {
            vec2 c = mc + vec2(i, j);
            vec3 bh = hash3(c, 41u);
            if (bh.x < boxes * 0.35) {
                vec2 bc = (c + 0.2 + 0.6 * bh.yz) * msize;
                vec2 ext = (fract(bh.y * 7.0) < 0.35 ? vec2(6.0, 14.0) : vec2(16.0, 6.0)) * k;
                vec2 q = abs(px - bc) - ext;
                float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0);
                col = mix(col, vec3(0.92, 0.91, 0.88), 1.0 - smoothstep(-0.5, 0.5, d));
                halo += vec3(0.9) * exp(-max(d, 0.0) / (20.0 * k));
            }
            vec3 hh = hash3(c, 51u);
            if (hh.x < heroes * 0.12) {
                vec2 hc = (c + 0.2 + 0.6 * hh.yz) * msize;
                vec2 q = (px - hc) / (vec2(24.0, 30.0) * k);
                halo += accent.rgb * 2.2 * exp(-dot(q, q));
            }
        }
    }
    col += halo * glow * 0.5;
    gl_FragColor = vec4(clamp(col, 0.0, 1.0), 1.0);
}
