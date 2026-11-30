import assert from "node:assert/strict";
import type { CodeProposalObject } from "../../types/game";
import { layoutProposal } from "../text/layout";
import { LiquidWorldSim } from "./world";

function proposal(
  id: string,
  x: number,
  z: number,
  status: CodeProposalObject["status"] = "ready",
): CodeProposalObject {
  return {
    id,
    type: "proposal",
    text: "Fix the login timeout handler",
    position: [x, 0, z],
    points: 1,
    relatedTo: [],
    proposalId: `p-${id}`,
    summary: "summary",
    path: "a.ts",
    why: "why",
    addedLines: 1,
    removedLines: 0,
    status,
  };
}

const runningWalk = {
  visibilityRadius: 20,
  interactionRadius: 1.6,
  speed: 5.5,
  targetReady: 10,
  generationStatus: "ready",
  mutating: false,
  paused: false,
};

{
  let collected: string[] = [];
  const sim = new LiquidWorldSim(
    800,
    600,
    { x: 0, y: 0 },
    {
      onMoved: () => {},
      onCollect: (id) => {
        assert.ok(!sim.entities.some((blob) => blob.id === id));
        collected.push(id);
      },
      onWalkSpeed: () => {},
    },
  );

  sim.sync({
    ...runningWalk,
    proposals: [proposal("a", 0.5, 0)],
    reducedMotion: true,
  });

  assert.equal(sim.entities.length, 1);
  const startMass = sim.player.mass + sim.entities[0].mass;

  // Place on top of player to force contact
  sim.entities[0].position = { x: 0.1, y: 0 };
  sim.entities[0].baseAxes = { x: 1.2, y: 1.2 };
  sim.entities[0].axes = { x: 1.2, y: 1.2 };
  sim.player.baseAxes = { x: 1.1, y: 1.1 };
  sim.player.axes = { x: 1.1, y: 1.1 };

  for (let i = 0; i < 36; i++) {
    sim.step(1 / 60);
  }
  assert.equal(sim.entities[0].phase.kind, "absorbing");
  assert.deepEqual(collected, []);

  for (let i = 0; i < 120; i++) {
    sim.step(1 / 60);
  }

  assert.equal(collected.length, 1);
  assert.equal(collected[0], "a");
  // Mass conserved within tolerance after absorb
  assert.ok(Math.abs(sim.player.mass - startMass) < 0.05);

  // Exactly-once: sync same id as ready again should not re-collect if still applied
  collected = [];
  sim.sync({
    ...runningWalk,
    proposals: [proposal("a", 0.2, 0)],
    reducedMotion: true,
  });
  // Force another absorb attempt if entity exists
  const ent = sim.entities.find((e) => e.id === "a");
  if (ent) {
    ent.position = { x: 0.05, y: 0 };
    for (let i = 0; i < 200; i++) sim.step(1 / 60);
  }
  assert.equal(collected.length, 0);
}

{
  const sim = new LiquidWorldSim(
    800,
    600,
    { x: 0, y: 0 },
    {
      onMoved: () => {},
      onCollect: () =>
        assert.fail("A graze or early retreat should never collect"),
      onWalkSpeed: () => {},
    },
  );
  sim.sync({
    ...runningWalk,
    proposals: [proposal("edge", 2.25, 0)],
    reducedMotion: false,
  });
  const blob = sim.entities[0];
  blob.baseAxes = { x: 1.2, y: 1.2 };
  blob.axes = { ...blob.baseAxes };

  for (let i = 0; i < 90; i++) sim.step(1 / 60);
  assert.equal(blob.phase.kind, "free");

  sim.player.position.x = 0.9;
  sim.step(1 / 60);
  assert.equal(blob.phase.kind, "absorbing");
  sim.player.position.x = -0.8;
  sim.step(1 / 60);
  assert.equal(blob.phase.kind, "free");
  assert.ok(
    sim.drainEvents().some((event) => event.type === "AbsorptionCancelled"),
  );
}

{
  const collected: string[] = [];
  const sim = new LiquidWorldSim(
    800,
    600,
    { x: 0, y: 0 },
    {
      onMoved: () => {},
      onCollect: (id) => collected.push(id),
      onWalkSpeed: () => {},
    },
  );
  sim.sync({
    ...runningWalk,
    proposals: [proposal("nearby", 7, 0)],
    reducedMotion: true,
  });
  sim.swallowProposal("nearby");
  assert.equal(sim.entities[0].phase.kind, "absorbing");
  assert.deepEqual(collected, []);
  for (let i = 0; i < 120; i++) sim.step(1 / 60);
  assert.deepEqual(collected, ["nearby"]);
}

{
  const sim = new LiquidWorldSim(
    800,
    600,
    { x: 0, y: 0 },
    {
      onMoved: () => {},
      onCollect: () => {},
      onWalkSpeed: () => {},
    },
  );
  sim.setWishVelocity({ x: 1, y: 0 });
  const x0 = sim.player.position.x;
  for (let i = 0; i < 30; i++) sim.step(1 / 60);
  assert.ok(sim.player.position.x > x0);
  assert.equal(sim.camera.center.x, sim.player.position.x);
  assert.equal(sim.camera.center.y, sim.player.position.y);
  sim.setZoom(1.5);
  sim.step(1 / 60);
  assert.equal(sim.getZoom(), 1.5);
}

{
  const sim = new LiquidWorldSim(
    800,
    600,
    { x: 0, y: 0 },
    {
      onMoved: () => {},
      onCollect: () =>
        assert.fail("A cancelled absorption should never collect"),
      onWalkSpeed: () => {},
    },
  );
  sim.sync({
    ...runningWalk,
    proposals: [proposal("cancelled", 0.5, 0)],
    reducedMotion: false,
  });
  const playerMass = sim.player.mass;
  const blob = sim.entities[0];
  const blobMass = blob.mass;
  const axes = { ...blob.baseAxes };

  for (let i = 0; i < 38; i++) sim.step(1 / 60);
  assert.equal(blob.phase.kind, "absorbing");
  assert.ok(sim.player.mass > playerMass);

  sim.cancelAbsorption();
  for (let i = 0; i < 90; i++) sim.step(1 / 60);
  assert.equal(blob.phase.kind, "free");
  assert.deepEqual(blob.baseAxes, axes);
  assert.equal(blob.mass, blobMass);
  assert.ok(Math.abs(sim.player.mass - playerMass) < 1e-8);
}

{
  const fullTitle = `Maintain the selected workspace across every refresh without losing ${"👨‍👩‍👧‍👦".repeat(26)} state.`;
  const measure = (line: string) => Array.from(line).length * 10;
  const layout = layoutProposal(fullTitle, 48, measure);
  assert.ok(layout.lines.length > 4);
  assert.equal(
    layout.lines.join("").replace(/\s/g, ""),
    fullTitle.replace(/\s/g, ""),
  );
  for (const line of layout.lines) {
    assert.ok(measure(line) <= 208);
    assert.ok(!line.startsWith("\u200d") && !line.endsWith("\u200d"));
  }
}

console.log("world.test.ts ok");
