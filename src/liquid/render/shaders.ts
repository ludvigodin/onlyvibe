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
uniform vec2 uViewWorld;
uniform vec2 uCamera;
uniform float uTime;
uniform int uBlobCount;
uniform int uStyleMode;
uniform vec3 uStyleColor;
uniform float uGlow;
uniform float uRoughness;
uniform float uMetallic;
uniform float uOpacity;
uniform float uRefraction;
uniform vec3 uDepths;
uniform int uPullIndex;
uniform vec2 uPull;
uniform float uMergeProgress;

// xy: world position, zw: semi-axes
uniform vec4 uBlobPosAxes[48];
// xy: orientation, z: kind, w: breathing phase
uniform vec4 uBlobOrient[48];
uniform vec4 uBlobColor[48];

out vec4 fragColor;

float contourRadius(vec2 q, float kind, float phase) {
  vec2 squared = q * q;
  float radial = squared.x + squared.y;
  if (kind == 2.0) return radial;

  vec2 direction = q * inversesqrt(max(radial, 0.0001));
  float x = direction.x;
  float y = direction.y;
  // Low angular harmonics give each blob a few broad, slowly shifting folds.
  vec2 wave = vec2(x * (4.0 * x * x - 3.0), y * (3.0 - 4.0 * y * y));
  float angle = phase + uTime * 0.34;
  float fold = dot(wave, vec2(cos(angle), sin(angle)));
  float bias = dot(direction, vec2(cos(phase), sin(phase)));
  float contour = 1.0 + 0.075 * fold + 0.075 * bias;

  // Round the shoulders while retaining room for multiline labels.
  if (kind == 1.0) return mix(radial, length(squared), 0.45) * contour;
  return radial * (0.5 * contour + 0.5);
}

vec3 gelBody(vec3 backdrop, vec3 tint, vec2 local, float ripple) {
  float depth = smoothstep(-0.74, 0.92, dot(local, vec2(0.41, 0.91)));
  vec3 tinted = mix(backdrop, tint, 0.30 + 0.26 * depth);

  // A broad reflection in the upper left gives the gel a lit surface and a colored core.
  vec2 highlight = (local - vec2(-0.32, -0.39)) * vec2(1.08, 1.48);
  float pearl = exp(-dot(highlight, highlight));
  vec3 body = mix(tinted, vec3(0.99, 1.0, 0.98), 0.13 + 0.50 * pearl);
  return mix(body, vec3(0.95, 1.0, 0.99), ripple * 0.22);
}

vec3 background(vec2 uv, vec2 world) {
  vec3 col = vec3(0.937, 0.944, 0.907);
  vec2 cool = uv - vec2(0.85, 0.17) + sin(uCamera * 0.028 * uDepths.x) * 0.30;
  vec2 warm = uv - vec2(0.15, 0.85) + sin(uCamera * 0.020 * uDepths.y) * 0.27;
  col = mix(col, vec3(0.770, 0.865, 0.823), 0.57 * exp(-3.4 * dot(cool, cool)));
  col = mix(col, vec3(0.993, 0.927, 0.810), 0.64 * exp(-4.2 * dot(warm, warm)));

  // Keep the dot grid anchored in world space to make travel visible.
  vec2 cell = fract(world / 0.72 + 0.5) - 0.5;
  float dotMask = 1.0 - smoothstep(0.011, 0.033, length(cell));
  col = mix(col, vec3(0.35, 0.43, 0.36), dotMask * 0.19 * uDepths.z);
  float grain = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
  return col + (grain - 0.5) * 0.021;
}

void main() {
  // Match the CSS projection: positive Y runs down, in CSS pixels at any backing scale.
  vec2 uv = vec2(gl_FragCoord.x, uResolution.y - gl_FragCoord.y) / uResolution;
  vec2 world = (uv - 0.5) * uViewWorld + uCamera;
  vec3 bg = background(uv, world);
  bool softLiquid = uStyleMode == 1;

  float playerField = 0.0;
  float proposalField = 0.0;
  float tintWeight = 0.0;
  float fog = 0.0;
  float mergeLight = 0.0;
  vec3 tintSum = vec3(0.0);
  vec2 localSum = vec2(0.0);
  for (int i = 0; i < 48; i++) {
    if (i >= uBlobCount) break;
    vec4 shape = uBlobPosAxes[i];
    vec4 orient = uBlobOrient[i];
    vec2 d = world - shape.xy;
    float reach = max(shape.z, shape.w) * 1.7;
    if (max(abs(d.x), abs(d.y)) > reach) continue;
    vec2 q = vec2(dot(d, orient.xy), dot(d, vec2(-orient.y, orient.x))) /
      max(shape.zw, vec2(0.001));
    float radius = contourRadius(q, orient.z, orient.w);
    if (i == uPullIndex) {
      radius *= 1.0 - clamp(dot(q, uPull), -0.16, 0.16);
    }
    if (orient.z == 0.0 && uMergeProgress > 0.0) {
      float wave = (length(q) - mix(0.16, 1.12, uMergeProgress)) / 0.21;
      mergeLight = exp(-wave * wave) * sin(3.14159 * uMergeProgress);
      radius *= 1.0 - 0.065 * mergeLight;
    }
    float kernel = max(0.0, 1.0 - radius / 2.28);
    float strength = kernel * kernel * 3.173;
    vec4 color = uBlobColor[i];
    if (orient.z == 2.0) {
      fog += strength * color.a;
      continue;
    }

    if (orient.z == 0.0) playerField = strength;
    else proposalField = max(proposalField, strength);
    float weight = strength * strength * color.a;
    tintSum += color.rgb * weight;
    // The light is fixed on screen even when an elongated player turns.
    vec2 lightSpace = softLiquid ? q.x * orient.xy + q.y * vec2(-orient.y, orient.x) : q;
    localSum += lightSpace * weight;
    tintWeight += weight;
  }

  // Adjacent proposals keep their silhouettes. Only the player can form a bridge.
  float field = playerField + proposalField;
  vec3 tint = tintSum / max(tintWeight, 0.00001);
  vec2 local = localSum / max(tintWeight, 0.00001);
  vec3 hue = mix(uStyleColor, tint, 0.72);
  vec3 pigment = mix(vec3(0.95, 0.975, 0.925), hue, 0.49);
  float slope = clamp(dot(local, vec2(0.25, 0.45)) + 0.5, 0.0, 1.0);
  float wash = smoothstep(0.98, 2.5, field);
  vec3 body = mix(pigment, vec3(0.96, 0.985, 0.95), wash * 0.65);

  if (uStyleMode == 0) {
    body = mix(pigment, vec3(0.97), 0.27);
  } else if (softLiquid) {
    body = gelBody(bg, hue, local, mergeLight);
  } else if (uStyleMode == 2) {
    body += vec3(0.035, 0.10, 0.135) * exp(-abs(field - 1.21) * 3.5);
  } else if (uStyleMode == 3) {
    body = mix(bg, pigment, uOpacity * 0.65 + slope * uRefraction * 0.21);
  } else if (uStyleMode == 4) {
    float bandOffset = (local.y + local.x * 0.24) * 2.65;
    float band = exp(-bandOffset * bandOffset);
    body = mix(body, mix(vec3(0.62, 0.72, 0.73), vec3(0.97), band), uMetallic * 0.65);
  } else if (uStyleMode == 5) {
    vec3 spectrum = 0.74 + 0.21 * cos(vec3(0.0, 2.0, 4.0) + slope * 5.6 + uTime * 0.23);
    body = mix(body, spectrum, 0.45);
  }

  vec2 gradient = vec2(dFdx(field), -dFdy(field));
  vec2 outward = -gradient / max(length(gradient), 0.00001);
  float light = dot(outward, normalize(vec2(-0.52, -0.85)));
  float edge = abs(field - 1.0);
  float bevel = exp(-edge * mix(14.0, 5.5, uRoughness));
  if (uStyleMode != 0 && !softLiquid) {
    float rimLight = max(light, 0.0);
    body = mix(body, hue * 0.76, bevel * (0.21 - 0.13 * light));
    float gloss = rimLight * rimLight * exp(-abs(field - 1.06) * 17.0);
    body = mix(body, vec3(0.99, 1.0, 0.97), gloss * (0.60 - 0.15 * uRoughness));
    body -= vec3(slope * 0.047);
  }

  float aa = max(0.003, fwidth(field) * 0.75);
  // The gel has a softly defined body over a broader falloff near its edge.
  float surface = softLiquid
    ? smoothstep(0.84 - aa, 1.14 + aa, field)
    : smoothstep(0.975 - aa, 1.025 + aa, field);
  float softness = smoothstep(0.22, 1.0, field);
  bg = mix(bg, vec3(0.73, 0.84, 0.80), clamp(fog * 0.19, 0.0, 0.28));
  float shadow = softLiquid ? 0.045 + 0.09 * slope : 0.09 + 0.10 * max(0.0, -light);
  bg = mix(bg, hue * (softLiquid ? 0.88 : 0.73), softness * shadow);
  bg += softness * uGlow * vec3(0.055, 0.085, 0.095);

  fragColor = vec4(mix(bg, body, surface), 1.0);
}
`;
