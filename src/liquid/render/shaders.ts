export const VERT_SRC = `#version 300 es
precision highp float;
const vec2 POS[3] = vec2[3](
  vec2(-1.0, -1.0),
  vec2( 3.0, -1.0),
  vec2(-1.0,  3.0)
);
void main() {
  gl_Position = vec4(POS[gl_VertexID], 0.0, 1.0);
}
`;

export const FRAG_SRC = `#version 300 es
precision highp float;

uniform vec2 uResolution;
uniform vec2 uCamera;
uniform float uZoom;
uniform float uWorldPx;
uniform float uTime;
uniform int uBlobCount;
uniform int uStyleMode;
uniform vec4 uStyleColor;
uniform float uGlow;
uniform float uRoughness;
uniform float uMetallic;
uniform float uOpacity;
uniform float uRefraction;
uniform vec3 uDepths;
uniform bool uReducedMotion;

// packed: xy=pos, zw=axes
uniform vec4 uBlobPosAxes[48];
// packed: xy=orient cos/sin, z=kind, w=alpha
uniform vec4 uBlobOrient[48];
// rgb tint
uniform vec4 uBlobColor[48];

out vec4 fragColor;

float contribution(vec2 p, vec2 center, vec2 axes, vec2 cs) {
  vec2 d = p - center;
  vec2 local = vec2(dot(d, cs), dot(d, vec2(-cs.y, cs.x)));
  vec2 q = local / max(axes, vec2(0.001));
  float r2 = dot(q, q);
  float k = max(0.0, 1.0 - r2 / 4.0);
  return k * k / 0.5625;
}

vec3 parallaxBg(vec2 world) {
  vec3 col = vec3(0.94, 0.95, 0.97);
  if (uReducedMotion) {
    return col;
  }
  float d0 = uDepths.x;
  float d1 = uDepths.y;
  float d2 = uDepths.z;
  vec2 p0 = world * 0.08 + uCamera * d0 * 0.02;
  vec2 p1 = world * 0.05 + uCamera * d1 * 0.03;
  vec2 p2 = world * 0.03 + uCamera * d2 * 0.04;
  float n0 = sin(p0.x * 3.1 + p0.y * 2.7) * 0.5 + 0.5;
  float n1 = sin(p1.x * 1.7 - p1.y * 2.1 + uTime * 0.15) * 0.5 + 0.5;
  float n2 = sin(p2.x * 0.9 + p2.y * 1.3 - uTime * 0.08) * 0.5 + 0.5;
  col = mix(col, vec3(0.88, 0.91, 0.96), n0 * 0.25);
  col = mix(col, vec3(0.82, 0.88, 0.94), n1 * 0.2);
  col = mix(col, vec3(0.9, 0.93, 0.98), n2 * 0.15);
  return col;
}

vec3 shade(float field, vec3 tint, vec3 bg, vec2 uv, float edge) {
  float fill = smoothstep(0.92, 1.08, field);
  vec3 base = mix(uStyleColor.rgb, tint, 0.65);

  if (uStyleMode == 1) {
    // gradient
    base = mix(base, base * vec3(1.15, 1.05, 0.9), uv.x * 0.5 + 0.25);
    base = mix(base, tint, 0.35 + 0.25 * sin(uTime * 0.4 + uv.y * 4.0));
  } else if (uStyleMode == 2) {
    // energy
    float glowRing = exp(-edge * edge * 18.0) * uGlow;
    base += vec3(0.25, 0.45, 0.9) * glowRing;
    base = mix(base, tint * 1.2, 0.3);
  } else if (uStyleMode == 3) {
    // glass
    float fres = pow(1.0 - clamp(edge * 2.0, 0.0, 1.0), 2.0);
    base = mix(bg, base, uOpacity);
    base += vec3(0.85) * fres * 0.45;
    base = mix(base, bg * 1.05, uRefraction * 0.25);
  } else if (uStyleMode == 4) {
    // chrome
    float fres = pow(1.0 - clamp(edge * 1.5, 0.0, 1.0), 1.5);
    vec3 env = mix(vec3(0.15), vec3(0.95), fres);
    base = mix(base * 0.4, env, uMetallic * 0.85 + fres * 0.4);
    base = mix(base, tint, 0.15);
  } else if (uStyleMode == 5) {
    // iridescent
    float ang = atan(uv.y - 0.5, uv.x - 0.5) + uTime * 0.3;
    vec3 spectral = 0.5 + 0.5 * cos(vec3(0.0, 2.0, 4.0) + ang * 3.0 + field * 2.0);
    base = mix(base, spectral, 0.55);
    base = mix(base, tint, 0.25);
    base += spectral * uGlow * 0.2 * exp(-edge * edge * 10.0);
  }

  float aa = fwidth(field) * 1.5;
  float alpha = smoothstep(1.0 - aa, 1.0 + aa, field) * uOpacity;
  // soft outer haze
  float haze = smoothstep(0.55, 1.0, field) * 0.35 * uGlow;
  vec3 outc = mix(bg, base, clamp(fill + haze, 0.0, 1.0));
  return outc;
}

void main() {
  vec2 frag = gl_FragCoord.xy;
  vec2 screen = frag;
  // Convert screen → world (y down in screen, world y is map z)
  vec2 world = (screen - uResolution * 0.5) / (uWorldPx * uZoom) + uCamera;

  vec3 bg = parallaxBg(world);

  float field = 0.0;
  vec3 tintAccum = vec3(0.0);
  float wAccum = 0.0;

  for (int i = 0; i < 48; i++) {
    if (i >= uBlobCount) break;
    vec4 pa = uBlobPosAxes[i];
    vec4 ori = uBlobOrient[i];
    vec4 col = uBlobColor[i];
    float c = contribution(world, pa.xy, pa.zw, ori.xy);
    field += c;
    float w = c * col.a;
    tintAccum += col.rgb * w;
    wAccum += w;
  }

  vec3 tint = wAccum > 1e-5 ? tintAccum / wAccum : uStyleColor.rgb;
  float edge = abs(field - 1.0);
  vec2 uv = frag / uResolution;
  vec3 shaded = shade(field, tint, bg, uv, edge);

  float presence = smoothstep(0.4, 1.05, field);
  fragColor = vec4(mix(bg, shaded, presence), 1.0);
}
`;
