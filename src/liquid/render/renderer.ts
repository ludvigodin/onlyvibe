import type { Camera } from "../sim/camera";
import type { MotionConfig } from "../sim/config";
import type { RenderBlob } from "../sim/types";
import type { StylePreset } from "../styles/presets";
import { createProgram, tryCreateWebGL2 } from "./gl";
import { FRAG_SRC, VERT_SRC } from "./shaders";

const MAX_BLOBS = 48;

export type LiquidRenderer = {
  gl: WebGL2RenderingContext;
  resize: (cssW: number, cssH: number, dpr: number) => void;
  draw: (
    blobs: RenderBlob[],
    camera: Camera,
    style: StylePreset,
    time: number,
    config: MotionConfig,
    reducedMotion: boolean,
  ) => void;
  dispose: () => void;
  lost: boolean;
};

export function createLiquidRenderer(
  canvas: HTMLCanvasElement,
): LiquidRenderer | null {
  const gl = tryCreateWebGL2(canvas);
  if (!gl) return null;

  let program: WebGLProgram;
  try {
    program = createProgram(gl, VERT_SRC, FRAG_SRC);
  } catch (e) {
    console.error(e);
    return null;
  }

  const vao = gl.createVertexArray();
  gl.bindVertexArray(vao);

  const locs = {
    uResolution: gl.getUniformLocation(program, "uResolution"),
    uCamera: gl.getUniformLocation(program, "uCamera"),
    uZoom: gl.getUniformLocation(program, "uZoom"),
    uWorldPx: gl.getUniformLocation(program, "uWorldPx"),
    uTime: gl.getUniformLocation(program, "uTime"),
    uBlobCount: gl.getUniformLocation(program, "uBlobCount"),
    uStyleMode: gl.getUniformLocation(program, "uStyleMode"),
    uStyleColor: gl.getUniformLocation(program, "uStyleColor"),
    uGlow: gl.getUniformLocation(program, "uGlow"),
    uRoughness: gl.getUniformLocation(program, "uRoughness"),
    uMetallic: gl.getUniformLocation(program, "uMetallic"),
    uOpacity: gl.getUniformLocation(program, "uOpacity"),
    uRefraction: gl.getUniformLocation(program, "uRefraction"),
    uDepths: gl.getUniformLocation(program, "uDepths"),
    uReducedMotion: gl.getUniformLocation(program, "uReducedMotion"),
    uBlobPosAxes: gl.getUniformLocation(program, "uBlobPosAxes"),
    uBlobOrient: gl.getUniformLocation(program, "uBlobOrient"),
    uBlobColor: gl.getUniformLocation(program, "uBlobColor"),
  };

  let lost = false;
  const onLost = (e: Event) => {
    e.preventDefault();
    lost = true;
  };
  const onRestored = () => {
    lost = false;
    try {
      program = createProgram(gl, VERT_SRC, FRAG_SRC);
      gl.bindVertexArray(vao);
      gl.viewport(0, 0, canvas.width, canvas.height);
    } catch (err) {
      console.error(err);
      lost = true;
    }
  };
  canvas.addEventListener("webglcontextlost", onLost, false);
  canvas.addEventListener("webglcontextrestored", onRestored, false);

  let cssW = 1;
  let cssH = 1;

  return {
    gl,
    get lost() {
      return lost;
    },
    set lost(v: boolean) {
      lost = v;
    },
    resize(w, h, dpr) {
      cssW = Math.max(1, w);
      cssH = Math.max(1, h);
      const scale = Math.min(dpr, 2);
      const bw = Math.max(1, Math.floor(cssW * scale));
      const bh = Math.max(1, Math.floor(cssH * scale));
      if (canvas.width !== bw || canvas.height !== bh) {
        canvas.width = bw;
        canvas.height = bh;
      }
      canvas.style.width = `${cssW}px`;
      canvas.style.height = `${cssH}px`;
      gl.viewport(0, 0, bw, bh);
    },
    draw(blobs, camera, style, time, config, reducedMotion) {
      if (lost || gl.isContextLost()) {
        lost = true;
        return;
      }
      // WebGL API — not a React hook (Biome matches the `use*` name).
      // biome-ignore lint/correctness/useHookAtTopLevel: gl.useProgram
      gl.useProgram(program);
      gl.bindVertexArray(vao);

      const resX = canvas.width;
      const resY = canvas.height;
      gl.uniform2f(locs.uResolution, resX, resY);
      gl.uniform2f(locs.uCamera, camera.center.x, camera.center.y);
      gl.uniform1f(locs.uZoom, camera.zoom);
      gl.uniform1f(locs.uWorldPx, config.worldPx);
      gl.uniform1f(locs.uTime, time);
      gl.uniform1i(locs.uStyleMode, style.mode);
      gl.uniform4f(
        locs.uStyleColor,
        style.baseColor[0],
        style.baseColor[1],
        style.baseColor[2],
        style.baseColor[3],
      );
      gl.uniform1f(locs.uGlow, style.glow);
      gl.uniform1f(locs.uRoughness, style.roughness);
      gl.uniform1f(locs.uMetallic, style.metallic);
      gl.uniform1f(locs.uOpacity, style.opacity);
      gl.uniform1f(locs.uRefraction, style.refraction);
      gl.uniform3f(
        locs.uDepths,
        config.backgroundDepths[0],
        config.backgroundDepths[1],
        config.backgroundDepths[2],
      );
      gl.uniform1i(locs.uReducedMotion, reducedMotion ? 1 : 0);

      const count = Math.min(blobs.length, MAX_BLOBS);
      gl.uniform1i(locs.uBlobCount, count);

      const posAxes = new Float32Array(MAX_BLOBS * 4);
      const orient = new Float32Array(MAX_BLOBS * 4);
      const color = new Float32Array(MAX_BLOBS * 4);
      for (let i = 0; i < count; i++) {
        const b = blobs[i];
        const o = i * 4;
        posAxes[o] = b.x;
        posAxes[o + 1] = b.y;
        posAxes[o + 2] = b.ax;
        posAxes[o + 3] = b.ay;
        const olen = Math.hypot(b.cos, b.sin) || 1;
        orient[o] = b.cos / olen;
        orient[o + 1] = b.sin / olen;
        orient[o + 2] = b.kind;
        orient[o + 3] = b.a;
        color[o] = b.r;
        color[o + 1] = b.g;
        color[o + 2] = b.b;
        color[o + 3] = b.a;
      }
      gl.uniform4fv(locs.uBlobPosAxes, posAxes);
      gl.uniform4fv(locs.uBlobOrient, orient);
      gl.uniform4fv(locs.uBlobColor, color);

      gl.disable(gl.DEPTH_TEST);
      gl.disable(gl.BLEND);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    },
    dispose() {
      canvas.removeEventListener("webglcontextlost", onLost, false);
      canvas.removeEventListener("webglcontextrestored", onRestored, false);
      gl.deleteVertexArray(vao);
      gl.deleteProgram(program);
    },
  };
}
