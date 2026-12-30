/*{
    "DESCRIPTION": "Contour: the picture cut into tone steps and drawn as the lines between them, like an engraved topographic map. Smoothing rounds the lines off; the tone curve sets where they crowd.",
    "CREDIT": "KOVVBOJ (original; look inspired by Ladybug's Contour)",
    "ISFVSN": "2",
    "CATEGORIES": [ "Stylize" ],
    "INPUTS": [
        { "NAME": "inputImage", "TYPE": "image" },

        { "NAME": "levels", "LABEL": "Levels", "TYPE": "float", "DEFAULT": 11.0, "MIN": 1.0, "MAX": 64.0 },
        { "NAME": "lineWidth", "LABEL": "Line width", "TYPE": "float", "DEFAULT": 1.6, "MIN": 0.2, "MAX": 8.0 },
        { "NAME": "smoothing", "LABEL": "Line smoothing", "TYPE": "float", "DEFAULT": 0.8, "MIN": 0.0, "MAX": 16.0 },
        { "NAME": "gamma", "LABEL": "Tone curve", "TYPE": "float", "DEFAULT": 2.0, "MIN": 0.1, "MAX": 4.0 },

        { "NAME": "ink", "LABEL": "Ink", "TYPE": "color", "DEFAULT": [ 0.09, 0.09, 0.09, 1.0 ] },
        { "NAME": "paper", "LABEL": "Paper", "TYPE": "color", "DEFAULT": [ 0.984, 0.973, 0.937, 1.0 ] },
        { "NAME": "quality", "LABEL": "Quality", "TYPE": "long", "DEFAULT": 1,
          "VALUES": [ 0, 1, 2 ], "LABELS": [ "Low", "Medium", "High" ] }
    ],
    "PASSES": [
        { "TARGET": "blurH", "WIDTH": "floor($WIDTH*($quality+2.0)/4.0)", "HEIGHT": "floor($HEIGHT*($quality+2.0)/4.0)" },
        { "TARGET": "blurV", "WIDTH": "floor($WIDTH*($quality+2.0)/4.0)", "HEIGHT": "floor($HEIGHT*($quality+2.0)/4.0)" },
        {}
    ]
}*/

// Passes 0-1 blur the luma (separable Gaussian) into a buffer at 50/75/100%
// of the output, by Quality. Pass 2 cuts it into `levels` steps and draws the
// step boundaries. A Tone curve above 1 crowds them into the shadows and
// leaves highlights clean. Distance is measured in output pixels with fwidth,
// so lines keep their width however steep the tone ramp is.
//
// Sizes are pixels at 1080p and scale with the output.

const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);

float lumaAt(vec2 uv) {
    if (PASSINDEX == 0) return dot(IMG_NORM_PIXEL(inputImage, uv).rgb, LUMA);
    return IMG_NORM_PIXEL(blurH, uv).r;
}

// One axis of the blur, in this pass's own texels. Each pair of texels shares
// one bilinear tap at their weighted centre, so 9 taps cover +-16 texels.
float blur1d(vec2 uv, vec2 texel) {
    float sigma = max(smoothing * (RENDERSIZE.y / 1080.0), 1e-3);
    float k = -0.5 / (sigma * sigma);
    float sum = lumaAt(uv), wsum = 1.0;
    for (int i = 1; i <= 8; i++) {
        float a = float(2 * i - 1), b = float(2 * i);
        float wa = exp(k * a * a), wb = exp(k * b * b);
        float w = wa + wb;
        if (w < 1e-4) break;
        vec2 o = texel * ((a * wa + b * wb) / w);
        sum += w * (lumaAt(uv + o) + lumaAt(uv - o));
        wsum += 2.0 * w;
    }
    return sum / wsum;
}

void main() {
    vec2 uv = isf_FragNormCoord;
    if (PASSINDEX == 0) {
        gl_FragColor = vec4(vec3(blur1d(uv, vec2(1.0 / RENDERSIZE.x, 0.0))), 1.0);
        return;
    }
    if (PASSINDEX == 1) {
        gl_FragColor = vec4(vec3(blur1d(uv, vec2(0.0, 1.0 / RENDERSIZE.y))), 1.0);
        return;
    }

    float y = IMG_NORM_PIXEL(blurV, uv).r;
    float level = pow(clamp(y, 0.0, 1.0), gamma) * levels;
    float dist = abs(fract(level + 0.5) - 0.5) / max(fwidth(level), 1e-5);
    float halfW = 0.5 * lineWidth * RENDERSIZE.y / 1080.0;
    float line = 1.0 - smoothstep(halfW - 0.5, halfW + 0.5, dist);
    gl_FragColor = vec4(mix(paper.rgb, ink.rgb, line), 1.0);
}
