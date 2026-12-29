/*{
    "DESCRIPTION": "ASCII ghost: the picture typed out in a small character ramp over a soft, blurred ghost of itself, with bloom. Dark areas thin out into spaced dotted rows.",
    "CREDIT": "KOVVBOJ (original; look inspired by Ladybug's ASCII Ghost)",
    "ISFVSN": "2",
    "CATEGORIES": [ "Stylize" ],
    "INPUTS": [
        { "NAME": "inputImage", "TYPE": "image" },

        { "NAME": "cellSize", "LABEL": "Cell size", "TYPE": "float", "DEFAULT": 12.0, "MIN": 4.0, "MAX": 48.0 },
        { "NAME": "charset", "LABEL": "Character set", "TYPE": "long", "DEFAULT": 0,
          "VALUES": [ 0, 1, 2 ], "LABELS": [ "Dotted rows", "Classic ramp", "Blocks" ] },
        { "NAME": "rhythm", "LABEL": "Dot rhythm", "TYPE": "float", "DEFAULT": 0.7, "MIN": 0.0, "MAX": 2.0 },
        { "NAME": "exposure", "LABEL": "Exposure", "TYPE": "float", "DEFAULT": 1.4, "MIN": 0.25, "MAX": 3.0 },
        { "NAME": "inkFloor", "LABEL": "Ink floor", "TYPE": "float", "DEFAULT": 0.55, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "photo", "LABEL": "Ghost", "TYPE": "float", "DEFAULT": 0.6, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "bloom", "LABEL": "Bloom", "TYPE": "float", "DEFAULT": 0.8, "MIN": 0.0, "MAX": 3.0 },
        { "NAME": "bloomRadius", "LABEL": "Bloom radius", "TYPE": "float", "DEFAULT": 18.0, "MIN": 1.0, "MAX": 60.0 },
        { "NAME": "colourAmount", "LABEL": "Saturation", "TYPE": "float", "DEFAULT": 0.0, "MIN": 0.0, "MAX": 3.0 },
        { "NAME": "quality", "LABEL": "Quality", "TYPE": "long", "DEFAULT": 1,
          "VALUES": [ 0, 1, 2 ], "LABELS": [ "Low", "Medium", "High" ] }
    ],
    "PASSES": [
        { "TARGET": "ghostH",
          "WIDTH": "floor($WIDTH*($quality*$quality*0.0625+$quality*0.0625+0.125))",
          "HEIGHT": "floor($HEIGHT*($quality*$quality*0.0625+$quality*0.0625+0.125))" },
        { "TARGET": "ghostV",
          "WIDTH": "floor($WIDTH*($quality*$quality*0.0625+$quality*0.0625+0.125))",
          "HEIGHT": "floor($HEIGHT*($quality*$quality*0.0625+$quality*0.0625+0.125))" },
        {}
    ]
}*/

// Passes 0-1 blur the source into a small buffer (1/8, 1/4 or 1/2 size by
// Quality), which serves twice: as the ghost photo under the type, and,
// squared, as the bloom over it. Pass 2 types each cell.
//
// The characters are drawn as distance fields (dots, bars, rings), not read
// from a font, so they stay crisp at any cell size. The ramp, darkest first:
//   (space) . : - = + % @
// Dotted rows replaces the three darkest steps with dots on every Nth row and
// column, N from Dot rhythm. Blocks draws a bar that fills from the bottom.
//
// Sizes are pixels at 1080p and scale with the output.

const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);
const float ASPECT = 1.4;  // cell height / width

vec3 ghostTap(vec2 uv) {
    if (PASSINDEX == 0) return IMG_NORM_PIXEL(inputImage, uv).rgb;
    return IMG_NORM_PIXEL(ghostH, uv).rgb;
}

// One axis of the blur, in this pass's texels; 9 bilinear taps cover +-16.
vec3 blur1d(vec2 uv, vec2 texel) {
    float sigma = max(bloomRadius * 0.5 * RENDERSIZE.y / 1080.0, 0.3);
    float k = -0.5 / (sigma * sigma);
    vec3 sum = ghostTap(uv);
    float wsum = 1.0;
    for (int i = 1; i <= 8; i++) {
        float a = float(2 * i - 1), b = float(2 * i);
        float wa = exp(k * a * a), wb = exp(k * b * b);
        float w = wa + wb;
        if (w < 1e-4) break;
        vec2 o = texel * ((a * wa + b * wb) / w);
        sum += w * (ghostTap(uv + o) + ghostTap(uv - o));
        wsum += 2.0 * w;
    }
    return sum / wsum;
}

float sdSeg(vec2 p, vec2 a, vec2 b) {
    vec2 pa = p - a, ba = b - a;
    return length(pa - ba * clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0));
}
float sdRing(vec2 p, vec2 c, float r) { return abs(length(p - c) - r); }

// Distance (in cell widths) to character `n` of the ramp, at `p` in a cell
// centred on 0 that is 1 wide and ASPECT tall. `stroke` is the half-width.
float glyph(int n, vec2 p, float stroke) {
    float h = ASPECT * 0.5;
    if (n == 1) return length(p - vec2(0.0, -0.55 * h)) - 1.6 * stroke;
    if (n == 2) return min(length(p - vec2(0.0, -0.5 * h)), length(p - vec2(0.0, 0.2 * h))) - 1.6 * stroke;
    if (n == 3) return sdSeg(p, vec2(-0.3, 0.0), vec2(0.3, 0.0)) - stroke;
    if (n == 4) return min(sdSeg(p, vec2(-0.3, 0.2 * h), vec2(0.3, 0.2 * h)),
                           sdSeg(p, vec2(-0.3, -0.2 * h), vec2(0.3, -0.2 * h))) - stroke;
    if (n == 5) return min(sdSeg(p, vec2(-0.32, 0.0), vec2(0.32, 0.0)),
                           sdSeg(p, vec2(0.0, -0.4 * h), vec2(0.0, 0.4 * h))) - stroke;
    if (n == 6) return min(min(sdRing(p, vec2(-0.2, 0.45 * h), 0.11), sdRing(p, vec2(0.2, -0.45 * h), 0.11)),
                           sdSeg(p, vec2(-0.3, -0.7 * h), vec2(0.3, 0.7 * h))) - stroke;
    if (n == 7) return min(min(sdRing(p, vec2(0.0), 0.32), sdRing(p, vec2(0.0), 0.1)),
                           sdSeg(p, vec2(0.32, 0.12), vec2(0.32, -0.3 * h))) - stroke;
    return 1e3;
}

void main() {
    vec2 uv = isf_FragNormCoord;
    if (PASSINDEX == 0) {
        gl_FragColor = vec4(blur1d(uv, vec2(1.0 / RENDERSIZE.x, 0.0)), 1.0);
        return;
    }
    if (PASSINDEX == 1) {
        gl_FragColor = vec4(blur1d(uv, vec2(0.0, 1.0 / RENDERSIZE.y)), 1.0);
        return;
    }

    vec2 px = uv * RENDERSIZE;
    float w = cellSize * RENDERSIZE.y / 1080.0;
    vec2 cell = vec2(w, w * ASPECT);
    vec2 g = floor(px / cell);
    vec2 centre = (g + 0.5) * cell;
    vec2 p = (px - centre) / w;

    vec3 c = IMG_NORM_PIXEL(inputImage, centre / RENDERSIZE).rgb;
    // The ramp is read on a slight curve so midtones land on - = + rather
    // than piling up at the top.
    float y = clamp(pow(dot(c, LUMA) * exposure, 1.15), 0.0, 1.0);
    int n = int(floor(y * 7.999));

    float ink = 0.0;
    float aa = 1.0 / w;  // one pixel, in cell widths
    float stroke = max(0.05, 0.5 * aa);
    if (charset == 2) {
        // Blocks: a bar filling the cell from the bottom.
        float top = -0.5 * ASPECT + ASPECT * float(n) / 7.0;
        ink = n == 0 ? 0.0 : step(abs(p.x), 0.45) * step(p.y, top);
    } else {
        if (charset == 0 && n >= 1 && n <= 3) {
            // Dotted rows: the dark steps become one dot on a sparse grid.
            int sp = 1 + int(floor(rhythm * 3.0 + 0.5));
            ivec2 gi = ivec2(g);
            n = (gi.x % sp == 0 && gi.y % sp == 0) ? 1 : 0;
        }
        ink = 1.0 - smoothstep(-aa, aa, glyph(n, p, stroke));
    }

    float yc = dot(c, LUMA);
    vec3 typeCol = max(mix(vec3(yc), c, colourAmount) * exposure, vec3(inkFloor));
    vec3 blur = IMG_NORM_PIXEL(ghostV, uv).rgb;
    blur = mix(vec3(dot(blur, LUMA)), blur, colourAmount);

    vec3 col = blur * photo;
    col = mix(col, typeCol, ink);
    col += blur * blur * blur * bloom * 0.35;
    gl_FragColor = vec4(clamp(col, 0.0, 1.0), 1.0);
}
