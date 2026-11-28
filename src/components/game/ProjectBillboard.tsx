import { useEffect, useMemo } from "react";
import * as THREE from "three";
import { useGameStore } from "../../stores/gameStore";

const W = 1024;
const H = 640;

function repoName(path: string): string {
  const parts = path.replace(/\\/g, "/").split("/").filter(Boolean);
  return parts[parts.length - 1] || "project";
}

function paintPreview(opts: {
  title: string | null;
  repo: string;
  revision: number;
  pending: number;
  score: number;
  mutating: boolean;
}): HTMLCanvasElement {
  const canvas = document.createElement("canvas");
  canvas.width = W;
  canvas.height = H;
  const ctx = canvas.getContext("2d");
  if (!ctx) return canvas;

  // Browser-chrome frame
  ctx.fillStyle = "#2a3138";
  roundRect(ctx, 0, 0, W, H, 28);
  ctx.fill();

  ctx.fillStyle = "#1a1f24";
  roundRect(ctx, 18, 18, W - 36, 56, 14);
  ctx.fill();

  const dots = ["#ff5f57", "#febc2e", "#28c840"];
  dots.forEach((c, i) => {
    ctx.beginPath();
    ctx.fillStyle = c;
    ctx.arc(48 + i * 28, 46, 9, 0, Math.PI * 2);
    ctx.fill();
  });

  ctx.fillStyle = "#9aa7b2";
  ctx.font = "500 22px ui-sans-serif, system-ui, sans-serif";
  ctx.fillText(`${opts.repo} · workspace r${opts.revision}`, 140, 54);

  // Viewport
  const grad = ctx.createLinearGradient(0, 90, 0, H);
  grad.addColorStop(0, "#e8f0ea");
  grad.addColorStop(1, "#c5d4c8");
  ctx.fillStyle = grad;
  roundRect(ctx, 18, 90, W - 36, H - 108, 18);
  ctx.fill();

  ctx.fillStyle = "#1a2228";
  ctx.font = "700 48px ui-sans-serif, system-ui, sans-serif";
  ctx.fillText("Project preview", 56, 170);

  if (opts.mutating) {
    ctx.fillStyle = "#c4922a";
    ctx.font = "600 36px ui-sans-serif, system-ui, sans-serif";
    ctx.fillText("Agents building + verifying…", 56, 250);
  } else if (opts.title) {
    ctx.fillStyle = "#2f6b4f";
    ctx.font = "600 28px ui-sans-serif, system-ui, sans-serif";
    ctx.fillText("Verified update", 56, 230);
    ctx.fillStyle = "#1a2228";
    ctx.font = "500 40px ui-sans-serif, system-ui, sans-serif";
    wrapText(ctx, opts.title, 56, 290, W - 120, 48);
  } else {
    ctx.fillStyle = "#5a6a74";
    ctx.font = "500 32px ui-sans-serif, system-ui, sans-serif";
    wrapText(
      ctx,
      "Walk into a proposal — council plans, builds, and verifies. This board refreshes when the project updates.",
      56,
      250,
      W - 120,
      42,
    );
  }

  // Stats strip
  ctx.fillStyle = "rgba(26, 34, 40, 0.88)";
  roundRect(ctx, 40, H - 120, W - 80, 72, 16);
  ctx.fill();
  ctx.fillStyle = "#f4f8fb";
  ctx.font = "500 26px ui-sans-serif, system-ui, sans-serif";
  ctx.fillText(`Score ${opts.score}`, 64, H - 74);
  ctx.fillText(`Pending ${opts.pending}`, 280, H - 74);
  ctx.fillText(
    opts.mutating ? "Status working" : opts.title ? "Status verified" : "Status idle",
    520,
    H - 74,
  );

  return canvas;
}

function roundRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
) {
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.arcTo(x + w, y, x + w, y + h, r);
  ctx.arcTo(x + w, y + h, x, y + h, r);
  ctx.arcTo(x, y + h, x, y, r);
  ctx.arcTo(x, y, x + w, y, r);
  ctx.closePath();
}

function wrapText(
  ctx: CanvasRenderingContext2D,
  text: string,
  x: number,
  y: number,
  maxWidth: number,
  lineHeight: number,
) {
  const words = text.split(/\s+/);
  let line = "";
  let yy = y;
  for (const word of words) {
    const test = line ? `${line} ${word}` : word;
    if (ctx.measureText(test).width > maxWidth && line) {
      ctx.fillText(line, x, yy);
      line = word;
      yy += lineHeight;
    } else {
      line = test;
    }
  }
  if (line) ctx.fillText(line, x, yy);
}

type Props = {
  position?: [number, number, number];
};

/** In-world project monitor — refreshes after each verified apply (canvas texture, not iframe). */
export function ProjectBillboard({ position = [7.5, 0, -5] }: Props) {
  const lastAppliedTitle = useGameStore((s) => s.lastAppliedTitle);
  const workspaceRevision = useGameStore((s) => s.workspaceRevision);
  const pendingCount = useGameStore((s) => s.pendingCount);
  const mutating = useGameStore((s) => s.mutating);
  const repoPath = useGameStore((s) => s.repoPath);
  const score = useGameStore((s) => s.score);

  const texture = useMemo(() => {
    const canvas = paintPreview({
      title: lastAppliedTitle,
      repo: repoName(repoPath),
      revision: workspaceRevision,
      pending: pendingCount,
      score,
      mutating,
    });
    const tex = new THREE.CanvasTexture(canvas);
    tex.colorSpace = THREE.SRGBColorSpace;
    tex.anisotropy = 4;
    tex.needsUpdate = true;
    return tex;
  }, [
    lastAppliedTitle,
    workspaceRevision,
    pendingCount,
    score,
    mutating,
    repoPath,
  ]);

  useEffect(() => () => texture.dispose(), [texture]);

  // Face world origin once — fixed signpost, does not track the player/camera.
  const yaw = Math.atan2(-position[0], -position[2]);

  return (
    <group position={position} rotation={[0, yaw, 0]}>
      <mesh position={[0, 1.05, 0]} castShadow>
        <cylinderGeometry args={[0.09, 0.12, 2.1, 12]} />
        <meshStandardMaterial color="#6a5f52" roughness={0.85} />
      </mesh>
      <mesh position={[0, 0.08, 0]} rotation={[-Math.PI / 2, 0, 0]}>
        <circleGeometry args={[0.42, 24]} />
        <meshStandardMaterial color="#5a5146" roughness={1} />
      </mesh>
      <group position={[0, 2.85, 0]}>
        <mesh>
          <planeGeometry args={[4.6, 2.875]} />
          <meshBasicMaterial map={texture} toneMapped={false} side={THREE.DoubleSide} />
        </mesh>
        <mesh position={[0, 0, -0.04]}>
          <planeGeometry args={[4.75, 3.02]} />
          <meshStandardMaterial color="#2a3138" roughness={0.7} side={THREE.DoubleSide} />
        </mesh>
      </group>
    </group>
  );
}
