import type { Camera } from "../sim/camera";
import type { MotionConfig } from "../sim/config";
import type { LiquidBlob } from "../sim/types";
import type { StylePreset } from "../styles/presets";
import { createProgram, tryCreateWebGL2 } from "./gl";
import { FRAG_SRC, VERT_SRC } from "./shaders";

const MAX_BLOBS = 48;

type LiquidRenderer = {
  resize: (cssW: number, cssH: number, dpr: number) => void;
  draw: (
    blobs: LiquidBlob[],
    camera: Camera,
    style: StylePreset,
    time: number,
    config: MotionConfig,
    reducedMotion: boolean,
  ) => void;
  dispose: () => void;
};

function createResources(gl: WebGL2RenderingContext) {
  const program = createProgram(gl, VERT_SRC, FRAG_SRC);
  const vao = gl.createVertexArray();
  return {
    program,
    vao,
    locs: {
      resolution: gl.getUniformLocation(program, "uResolution"),
      viewWorld: gl.getUniformLocation(program, "uViewWorld"),
      camera: gl.getUniformLocation(program, "uCamera"),
      time: gl.getUniformLocation(program, "uTime"),
      blobCount: gl.getUniformLocation(program, "uBlobCount"),
      styleMode: gl.getUniformLocation(program, "uStyleMode"),
      styleColor: gl.getUniformLocation(program, "uStyleColor"),
      glow: gl.getUniformLocation(program, "uGlow"),
      roughness: gl.getUniformLocation(program, "uRoughness"),
      metallic: gl.getUniformLocation(program, "uMetallic"),
      opacity: gl.getUniformLocation(program, "uOpacity"),
      refraction: gl.getUniformLocation(program, "uRefraction"),
      depths: gl.getUniformLocation(program, "uDepths"),
      pullIndex: gl.getUniformLocation(program, "uPullIndex"),
      pull: gl.getUniformLocation(program, "uPull"),
      mergeProgress: gl.getUniformLocation(program, "uMergeProgress"),
      posAxes: gl.getUniformLocation(program, "uBlobPosAxes[0]"),
      orient: gl.getUniformLocation(program, "uBlobOrient[0]"),
      color: gl.getUniformLocation(program, "uBlobColor[0]"),
    },
  };
}

export function createLiquidRenderer(
  canvas: HTMLCanvasElement,
): LiquidRenderer | null {
  const gl = tryCreateWebGL2(canvas);
  if (!gl) return null;

  let resources: ReturnType<typeof createResources> | null;
  try {
    resources = createResources(gl);
  } catch (error) {
    console.error(error);
    return null;
  }

  const posAxes = new Float32Array(MAX_BLOBS * 4);
  const orient = new Float32Array(MAX_BLOBS * 4);
  const color = new Float32Array(MAX_BLOBS * 4);
  const onLost = (event: Event) => {
    event.preventDefault();
    resources = null;
  };
  const onRestored = () => {
    try {
      resources = createResources(gl);
      gl.viewport(0, 0, canvas.width, canvas.height);
    } catch (error) {
      console.error(error);
    }
  };
  canvas.addEventListener("webglcontextlost", onLost);
  canvas.addEventListener("webglcontextrestored", onRestored);

  return {
    resize(width, height, dpr) {
      const w = Math.max(1, Math.round(width * dpr));
      const h = Math.max(1, Math.round(height * dpr));
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
      }
      gl.viewport(0, 0, w, h);
    },
    draw(blobs, camera, style, time, config, reducedMotion) {
      if (!resources || gl.isContextLost()) return;
      const { program, vao, locs } = resources;
      // biome-ignore lint/correctness/useHookAtTopLevel: WebGL API.
      gl.useProgram(program);
      gl.bindVertexArray(vao);

      const worldScale = config.worldPx * camera.zoom;
      gl.uniform2f(locs.resolution, canvas.width, canvas.height);
      gl.uniform2f(
        locs.viewWorld,
        camera.viewport.x / worldScale,
        camera.viewport.y / worldScale,
      );
      gl.uniform2f(locs.camera, camera.center.x, camera.center.y);
      gl.uniform1f(locs.time, reducedMotion ? 0 : time);
      gl.uniform1i(locs.styleMode, style.mode);
      const [r, g, b] = style.baseColor;
      gl.uniform3f(locs.styleColor, r, g, b);
      gl.uniform1f(locs.glow, style.glow);
      gl.uniform1f(locs.roughness, style.roughness);
      gl.uniform1f(locs.metallic, style.metallic);
      gl.uniform1f(locs.opacity, style.opacity);
      gl.uniform1f(locs.refraction, style.refraction);
      gl.uniform3f(locs.depths, ...config.backgroundDepths);

      const count = Math.min(blobs.length, MAX_BLOBS);
      const animateGel = style.id === "gradient" && !reducedMotion;
      let pullIndex = -1;
      let pullX = 0;
      let pullY = 0;
      let mergeProgress = 0;
      gl.uniform1i(locs.blobCount, count);
      for (let i = 0; i < count; i++) {
        const blob = blobs[i];
        const offset = i * 4;
        posAxes[offset] = blob.position.x;
        posAxes[offset + 1] = blob.position.y;
        posAxes[offset + 2] = blob.axes.x;
        posAxes[offset + 3] = blob.axes.y;
        orient[offset] = blob.orient.x;
        orient[offset + 1] = blob.orient.y;
        orient[offset + 2] =
          blob.kind === "proposal" ? 1 : blob.kind === "fog" ? 2 : 0;
        orient[offset + 3] = blob.breathePhase;
        color.set(blob.materialTint, offset);

        if (!animateGel || blob.kind !== "proposal") continue;
        if (blob.phase.kind === "absorbing") {
          mergeProgress = Math.min(1, blob.phase.elapsed / blob.phase.duration);
        } else if (pullIndex === -1 && blob.status === "ready" && blob.anchor) {
          // The visible blobs are already ordered by distance. Use the existing drift
          // for the nearest one's visual stretch so it eases with the simulation.
          pullIndex = i;
          const dx = blob.position.x - blob.anchor.x;
          const dy = blob.position.y - blob.anchor.y;
          pullX = 0.42 * (dx * blob.orient.x + dy * blob.orient.y);
          pullY = 0.42 * (dy * blob.orient.x - dx * blob.orient.y);
        }
      }
      gl.uniform1i(locs.pullIndex, mergeProgress > 0 ? -1 : pullIndex);
      gl.uniform2f(locs.pull, pullX, pullY);
      gl.uniform1f(locs.mergeProgress, mergeProgress);
      gl.uniform4fv(locs.posAxes, posAxes, 0, count * 4);
      gl.uniform4fv(locs.orient, orient, 0, count * 4);
      gl.uniform4fv(locs.color, color, 0, count * 4);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    },
    dispose() {
      canvas.removeEventListener("webglcontextlost", onLost);
      canvas.removeEventListener("webglcontextrestored", onRestored);
      if (resources) {
        gl.deleteVertexArray(resources.vao);
        gl.deleteProgram(resources.program);
      }
    },
  };
}
