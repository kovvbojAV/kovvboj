/*{
    "DESCRIPTION": "Quadtree zoom: the frame split into boxes that keep splitting wherever there's detail, each box showing its own patch of the picture magnified, framed by a thin border.",
    "CREDIT": "KOVVBOJ (original; look inspired by Ladybug's Quadtree Zoom)",
    "ISFVSN": "2",
    "CATEGORIES": [ "Stylize" ],
    "INPUTS": [
        { "NAME": "inputImage", "TYPE": "image" },

        { "NAME": "maxBox", "LABEL": "Largest box", "TYPE": "float", "DEFAULT": 128.0, "MIN": 16.0, "MAX": 512.0 },
        { "NAME": "minBox", "LABEL": "Smallest box", "TYPE": "float", "DEFAULT": 16.0, "MIN": 2.0, "MAX": 256.0 },
        { "NAME": "threshold", "LABEL": "Detail threshold", "TYPE": "float", "DEFAULT": 0.18, "MIN": 0.0, "MAX": 1.0 },
        { "NAME": "zoom", "LABEL": "Zoom", "TYPE": "float", "DEFAULT": 2.0, "MIN": 0.25, "MAX": 8.0 },
        { "NAME": "boxContrast", "LABEL": "Box contrast", "TYPE": "float", "DEFAULT": 2.0, "MIN": 0.0, "MAX": 4.0 },
        { "NAME": "borderWidth", "LABEL": "Border width", "TYPE": "float", "DEFAULT": 1.0, "MIN": 0.0, "MAX": 8.0 },
        { "NAME": "border", "LABEL": "Border", "TYPE": "color", "DEFAULT": [ 1.0, 1.0, 1.0, 1.0 ] },
        { "NAME": "colourMode", "LABEL": "Colour", "TYPE": "long", "DEFAULT": 0,
          "VALUES": [ 0, 1 ], "LABELS": [ "Mono", "Original" ] },
        { "NAME": "quality", "LABEL": "Quality", "TYPE": "long", "DEFAULT": 1,
          "VALUES": [ 0, 1, 2 ], "LABELS": [ "Low", "Medium", "High" ] }
    ]
}*/

// Every pixel walks down the same tree: at each level it finds the box it's in
// (by position alone), measures that box's detail from a fixed grid of taps,
// and stops if the detail is under the threshold or the next box would be too
// small. Boxes are aligned to a grid of the largest size, so every pixel of a
// box makes the same decisions and boxes never overlap.
//
// Quality sets the deepest level (3, 4 or 5 splits) and the detail grid (3x3,
// 4x4 or 5x5 taps per box). Sizes are pixels at 1080p and scale with the output.

const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);

vec3 src(vec2 px) {
    return IMG_NORM_PIXEL(inputImage, clamp(px / RENDERSIZE, 0.0, 1.0)).rgb;
}

// Standard deviation of luma over an n x n grid of taps inside the box.
float detail(vec2 origin, float size, int n) {
    float sum = 0.0, sum2 = 0.0;
    for (int j = 0; j < 5; j++) {
        if (j >= n) break;
        for (int i = 0; i < 5; i++) {
            if (i >= n) break;
            float y = dot(src(origin + (vec2(i, j) + 0.5) / float(n) * size), LUMA);
            sum += y;
            sum2 += y * y;
        }
    }
    float m = sum / float(n * n);
    return sqrt(max(sum2 / float(n * n) - m * m, 0.0));
}

void main() {
    vec2 px = isf_FragNormCoord * RENDERSIZE;
    float k1080 = RENDERSIZE.y / 1080.0;
    int depth = 3 + quality;
    int taps = 3 + quality;

    float size = maxBox * k1080;
    vec2 origin = floor(px / size) * size;
    for (int d = 0; d < 5; d++) {
        if (d >= depth || size * 0.5 < minBox * k1080) break;
        if (detail(origin, size, taps) < threshold * 0.5) break;
        size *= 0.5;
        origin = floor(px / size) * size;
    }

    // The box's own patch, magnified about its centre.
    vec2 centre = origin + size * 0.5;
    vec3 c = src(centre + (px - centre) / zoom);
    if (colourMode == 0) c = vec3(dot(c, LUMA));
    c = clamp((c - 0.5) * boxContrast + 0.5, 0.0, 1.0);

    vec2 local = px - origin;
    float edge = min(min(local.x, local.y), min(size - local.x, size - local.y));
    float w = borderWidth * k1080;
    float line = w > 0.0 ? 1.0 - smoothstep(w - 0.5, w + 0.5, edge) : 0.0;
    gl_FragColor = vec4(mix(c, border.rgb, line), 1.0);
}
