/*{
    "DESCRIPTION": "Tone geometry: the picture rebuilt on a grid of small marks. Where there's detail, each cell draws a thin line, a ring or a heavy bar by how bright it is, in the picture's own colour, with a soft glow.",
    "CREDIT": "KOVVBOJ (original; look inspired by Ladybug's Tone Geometry)",
    "ISFVSN": "2",
    "CATEGORIES": [ "Stylize" ],
    "INPUTS": [
        { "NAME": "inputImage", "TYPE": "image" },

        { "NAME": "spacing", "LABEL": "Grid spacing", "TYPE": "float", "DEFAULT": 13.0, "MIN": 4.0, "MAX": 80.0 },
        { "NAME": "lineFloor", "LABEL": "Line floor", "TYPE": "float", "DEFAULT": 0.24, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "ringFrom", "LABEL": "Ring from", "TYPE": "float", "DEFAULT": 0.32, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "barFrom", "LABEL": "Bar highlight", "TYPE": "float", "DEFAULT": 0.72, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "edgeSensitivity", "LABEL": "Edge sensitivity", "TYPE": "float", "DEFAULT": 0.45, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "density", "LABEL": "Density", "TYPE": "float", "DEFAULT": 0.9, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "barLength", "LABEL": "Bar length", "TYPE": "float", "DEFAULT": 1.6, "MIN": 0.2, "MAX": 2.8 },
        { "NAME": "barWidth", "LABEL": "Bar width", "TYPE": "float", "DEFAULT": 0.44, "MIN": 0.05, "MAX": 1.0 },
        { "NAME": "glow", "LABEL": "Glow", "TYPE": "float", "DEFAULT": 0.35, "MIN": 0.0, "MAX": 2.0 },

        { "NAME": "colourFrom", "LABEL": "Colour", "TYPE": "long", "DEFAULT": 1,
          "VALUES": [ 0, 1 ], "LABELS": [ "Ink", "Source" ] },
        { "NAME": "ink", "LABEL": "Ink", "TYPE": "color", "DEFAULT": [ 0.945, 0.945, 0.937, 1.0 ] },
        { "NAME": "background", "LABEL": "Background", "TYPE": "color", "DEFAULT": [ 0.11, 0.11, 0.11, 1.0 ] },
        { "NAME": "quality", "LABEL": "Quality", "TYPE": "long", "DEFAULT": 1,
          "VALUES": [ 0, 1, 2 ], "LABELS": [ "Low", "Medium", "High" ] }
    ]
}*/

// Sizes are pixels at 1080p and scale with the output.
//
// Every cell reads the picture once (tone and local contrast at its centre)
// and picks one mark. A pixel draws the marks of the cells around it, so bars
// taller than a cell and glow both cross cell borders. Quality sets how far
// out it looks: Low = the column above and below (bars only, no glow),
// Medium = 3x3, High = 5x5 for a wider glow.

const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);
const float RING = 0.33;   // ring radius, in cells
const float THIN = 0.07;   // thin line half-width, in cells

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

float sdBox(vec2 p, vec2 b) {
    vec2 d = abs(p) - b;
    return length(max(d, 0.0)) + min(max(d.x, d.y), 0.0);
}

// The mark cell `g` draws, as a signed distance (in cells) from `p`, plus its
// colour. A cell with nothing returns a large distance.
float mark(vec2 g, vec2 p, float cell, out vec3 col) {
    vec2 uv = (g + 0.5) * cell / RENDERSIZE;
    vec2 o = 0.5 * cell / RENDERSIZE;
    vec3 c = IMG_NORM_PIXEL(inputImage, uv).rgb;
    float l = dot(IMG_NORM_PIXEL(inputImage, uv - vec2(o.x, 0.0)).rgb, LUMA);
    float r = dot(IMG_NORM_PIXEL(inputImage, uv + vec2(o.x, 0.0)).rgb, LUMA);
    float d = dot(IMG_NORM_PIXEL(inputImage, uv - vec2(0.0, o.y)).rgb, LUMA);
    float u = dot(IMG_NORM_PIXEL(inputImage, uv + vec2(0.0, o.y)).rgb, LUMA);
    // Tone in linear-ish light: the marks are for the brighter half of the
    // picture, so shadows stay empty background.
    float y = pow((dot(c, LUMA) * 2.0 + l + r + d + u) / 6.0, 2.0);
    float edge = length(vec2(r - l, u - d));

    // Saturate the source a little so marks read as colour, not grey.
    float cy = dot(c, LUMA);
    col = colourFrom == 1 ? clamp((cy + (c - cy) * 1.8) * 1.35, 0.0, 1.0) : ink.rgb;

    // Flat highlights draw bars, bright or detailed midtones draw rings,
    // dimmer detail draws a thin line, and the rest stays empty.
    vec3 h = hash3(g, 3u);
    bool detail = edge > (1.0 - edgeSensitivity) * 0.12;
    if (h.x > density || y < lineFloor) return 1e3;
    vec2 q = p - (g + 0.5);
    if (y > barFrom && !detail) return sdBox(q, vec2(barWidth, barLength) * 0.5);
    if (y > ringFrom) return abs(length(q) - RING) - 0.06;
    if (detail) return sdBox(q, vec2(THIN, 0.3 + 0.3 * h.y));
    return 1e3;
}

void main() {
    vec2 px = isf_FragNormCoord * RENDERSIZE;
    float k1080 = RENDERSIZE.y / 1080.0;
    float cell = spacing * k1080;
    vec2 p = px / cell;
    vec2 g = floor(p);
    float aa = 1.0 / cell;  // one pixel, in cells

    int reachX = quality == 0 ? 0 : (quality == 1 ? 1 : 2);
    int reachY = max(reachX, 1);  // bars reach a cell up and down
    float glowR = quality == 2 ? 1.2 : 0.6;

    vec3 col = background.rgb;
    vec3 halo = vec3(0.0);
    for (int j = -2; j <= 2; j++) {
        if (abs(j) > reachY) continue;
        for (int i = -2; i <= 2; i++) {
            if (abs(i) > reachX) continue;
            vec3 c;
            float sd = mark(g + vec2(i, j), p, cell, c);
            if (sd > 50.0) continue;
            col = mix(col, c, 1.0 - smoothstep(-aa, aa, sd));
            if (quality > 0) halo += c * exp(-max(sd, 0.0) / glowR * 4.0);
        }
    }
    col += halo * glow * 0.35;
    gl_FragColor = vec4(clamp(col, 0.0, 1.0), 1.0);
}
