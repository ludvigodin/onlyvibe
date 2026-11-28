import { useFrame } from "@react-three/fiber";
import { useRef, type RefObject } from "react";
import * as THREE from "three";
import { useGameStore } from "../../stores/gameStore";
import { readWalkInput } from "./inputKeys";
import { playerMotion } from "./playerMotion";

const SKIN = "#e8c4a8";
const HAIR = "#3a2f28";
const SHIRT = "#2a6b4a";
const SHIRT_DARK = "#1f5138";
const PANTS = "#2c3530";
const SHOE = "#1a1f1c";

const TURN_RATE = 2.6;
const JUMP_LEAD = 0.085;
const JUMP_VEL = 5.2;
const GRAVITY = 14.5;
const GROUND_Y = 0;
const BACKWARD_FACTOR = 0.65;
const ACCEL_UP = 5.5;
const ACCEL_DOWN = 12;

/** Smoothstep 0→1 */
function smooth(edge0: number, edge1: number, x: number): number {
  const t = Math.min(1, Math.max(0, (x - edge0) / (edge1 - edge0)));
  return t * t * (3 - 2 * t);
}

type LimbRefs = {
  hip: RefObject<THREE.Group | null>;
  knee: RefObject<THREE.Group | null>;
  foot: RefObject<THREE.Group | null>;
};

type ArmRefs = {
  shoulder: RefObject<THREE.Group | null>;
  elbow: RefObject<THREE.Group | null>;
};

type PlayerProps = {
  onMoved: (pos: [number, number, number], distanceDelta: number) => void;
};

export function Player({ onMoved }: PlayerProps) {
  const group = useRef<THREE.Group>(null);
  const body = useRef<THREE.Group>(null);
  const pelvis = useRef<THREE.Group>(null);
  const torso = useRef<THREE.Group>(null);
  const head = useRef<THREE.Group>(null);

  const leftLeg: LimbRefs = {
    hip: useRef<THREE.Group>(null),
    knee: useRef<THREE.Group>(null),
    foot: useRef<THREE.Group>(null),
  };
  const rightLeg: LimbRefs = {
    hip: useRef<THREE.Group>(null),
    knee: useRef<THREE.Group>(null),
    foot: useRef<THREE.Group>(null),
  };
  const leftArm: ArmRefs = {
    shoulder: useRef<THREE.Group>(null),
    elbow: useRef<THREE.Group>(null),
  };
  const rightArm: ArmRefs = {
    shoulder: useRef<THREE.Group>(null),
    elbow: useRef<THREE.Group>(null),
  };

  const heading = useRef(0);
  const speed = useRef(0);
  const verticalVel = useRef(0);
  const jumping = useRef(false);
  const jumpPrep = useRef(0);
  const phase = useRef(0);
  const gait = useRef(0);
  const turnLean = useRef(0);
  const idleT = useRef(0);
  const landDrop = useRef(0);
  const lastReportedSpeed = useRef(-1);
  const speedReportAccum = useRef(0);
  const maxSpeed = useGameStore((s) => s.constants.speed);
  const setWalkSpeed = useGameStore((s) => s.setWalkSpeed);
  const start = useGameStore.getState().position;

  useFrame((_, delta) => {
    if (!group.current || !body.current) return;
    const dt = Math.min(delta, 0.05);
    const input = readWalkInput();

    if (input.left) heading.current += TURN_RATE * dt * input.left;
    if (input.right) heading.current -= TURN_RATE * dt * input.right;

    const cap = Math.max(1, maxSpeed);
    let targetSpeed = 0;
    if (input.forward) targetSpeed = cap * input.forward;
    else if (input.backward) targetSpeed = -cap * BACKWARD_FACTOR * input.backward;

    const accelerating =
      Math.abs(targetSpeed) > Math.abs(speed.current) &&
      speed.current * targetSpeed >= 0;
    const acceleration = accelerating
      ? ACCEL_UP * (Math.abs(targetSpeed) / cap)
      : ACCEL_DOWN;
    const deltaSpeed = Math.max(
      -acceleration * dt,
      Math.min(acceleration * dt, targetSpeed - speed.current),
    );
    speed.current += deltaSpeed;

    const prevX = group.current.position.x;
    const prevZ = group.current.position.z;
    const sinH = Math.sin(heading.current);
    const cosH = Math.cos(heading.current);
    group.current.position.x += sinH * speed.current * dt;
    group.current.position.z += cosH * speed.current * dt;

    const onGround = group.current.position.y <= GROUND_Y + 0.02;
    if (input.jump && onGround && !jumping.current && jumpPrep.current <= 0) {
      jumpPrep.current = JUMP_LEAD;
    }
    if (jumpPrep.current > 0) {
      jumpPrep.current = Math.max(0, jumpPrep.current - dt);
      group.current.position.y +=
        (GROUND_Y - group.current.position.y) * (1 - Math.exp(-dt * 18));
      if (Math.abs(GROUND_Y - group.current.position.y) < 1e-3) {
        group.current.position.y = GROUND_Y;
      }
      if (jumpPrep.current === 0) {
        verticalVel.current = JUMP_VEL;
        jumping.current = true;
      }
    }
    if (jumping.current || group.current.position.y > GROUND_Y + 0.05) {
      if (group.current.position.y > GROUND_Y + 0.05) {
        jumping.current = true;
        jumpPrep.current = 0;
      }
      verticalVel.current -= GRAVITY * dt;
      group.current.position.y += verticalVel.current * dt;
      if (group.current.position.y <= GROUND_Y) {
        group.current.position.y = GROUND_Y;
        landDrop.current = Math.min(0.1, Math.abs(verticalVel.current) * 0.012);
        verticalVel.current = 0;
        jumping.current = false;
      }
    } else if (jumpPrep.current <= 0) {
      group.current.position.y = GROUND_Y;
      verticalVel.current = 0;
      jumping.current = false;
    }

    landDrop.current += (0 - landDrop.current) * (1 - Math.exp(-dt * 8));
    group.current.rotation.y = heading.current;

    const absSpeed = Math.abs(speed.current);
    const reverse = speed.current < -0.08 ? -1 : 1;

    // Blend into a walking gait; settle when nearly stopped.
    const gaitTarget = smooth(0.08, 1.1, absSpeed);
    gait.current += (gaitTarget - gait.current) * (1 - Math.exp(-dt * 8));

    // Cadence scales with speed (cycles/sec); phase is one full left-heel→left-heel cycle.
    const cadence = 1.05 + Math.pow(absSpeed, 0.48) * 0.42;
    if (gait.current > 0.02) {
      phase.current = (phase.current + cadence * dt * reverse) % 1;
      if (phase.current < 0) phase.current += 1;
    }
    idleT.current += dt;

    const turnInput = (input.left ? 1 : 0) - (input.right ? 1 : 0);
    turnLean.current += (turnInput * 0.22 - turnLean.current) * (1 - Math.exp(-dt * 10));

    const g = gait.current;
    const run = smooth(3.2, 5.2, absSpeed);
    const crouch =
      jumpPrep.current > 0 ? -(1 - jumpPrep.current / JUMP_LEAD) * 0.1 : 0;
    const air = jumping.current ? 1 : 0;

    // Pelvis: bob highest mid-stance, drop at heel strike; slight lateral sway over stance foot.
    const bob =
      g *
      (1 - air) *
      (0.012 + 0.028 * g) *
      Math.sin(phase.current * Math.PI * 2);
    const sway =
      g * (1 - air) * 0.035 * Math.sin(phase.current * Math.PI * 2 + Math.PI * 0.5);
    const idleSway = (1 - g) * (1 - air) * 0.012 * Math.sin(idleT.current * 1.1);
    const idleBob = (1 - g) * (1 - air) * 0.006 * Math.sin(idleT.current * 0.7);

    body.current.position.y = bob + idleBob + crouch - landDrop.current;
    body.current.position.x = sway + idleSway;
    body.current.rotation.z = turnLean.current + sway * 0.8;
    body.current.rotation.x = air
      ? Math.min(0.28, Math.max(-0.18, -verticalVel.current * 0.025))
      : crouch * 2.2 + g * 0.04;

    if (pelvis.current) {
      // Counter-rotate pelvis with stride (left foot forward → pelvis yaws opposite).
      const strideYaw = g * 0.14 * Math.sin(phase.current * Math.PI * 2);
      pelvis.current.rotation.y = -strideYaw;
      pelvis.current.rotation.z = g * 0.06 * Math.sin(phase.current * Math.PI * 2);
    }
    if (torso.current) {
      const counter = g * 0.18 * Math.sin(phase.current * Math.PI * 2);
      torso.current.rotation.y = counter;
      torso.current.rotation.z = -turnLean.current * 0.35 - sway * 0.4;
    }
    if (head.current) {
      head.current.rotation.y = -g * 0.08 * Math.sin(phase.current * Math.PI * 2);
      head.current.rotation.x = air * -0.08 + crouch * 0.4;
    }

    // Legs: phase 0 = left heel strike. Swing uses raised knee; stance stays straighter.
    poseLeg(leftLeg, phase.current, g, run, air, crouch, 1);
    poseLeg(rightLeg, (phase.current + 0.5) % 1, g, run, air, crouch, -1);

    // Arms: contralateral to legs, with elbow bend on forward swing.
    poseArm(leftArm, (phase.current + 0.5) % 1, g, run, air, crouch, 1);
    poseArm(rightArm, phase.current, g, run, air, crouch, -1);

    const dx = group.current.position.x - prevX;
    const dz = group.current.position.z - prevZ;
    const distanceDelta = Math.hypot(dx, dz);
    const pos: [number, number, number] = [
      group.current.position.x,
      group.current.position.y,
      group.current.position.z,
    ];
    onMoved(pos, distanceDelta);

    playerMotion.heading = heading.current;
    playerMotion.speed = absSpeed;

    speedReportAccum.current += dt;
    if (
      speedReportAccum.current >= 0.1 ||
      Math.abs(absSpeed - lastReportedSpeed.current) > 0.15
    ) {
      speedReportAccum.current = 0;
      if (Math.abs(absSpeed - lastReportedSpeed.current) > 0.02) {
        lastReportedSpeed.current = absSpeed;
        setWalkSpeed(absSpeed);
      }
    }
  });

  return (
    <group ref={group} position={start}>
      <group ref={body}>
        <mesh rotation={[-Math.PI / 2, 0, 0]} position={[0, 0.02, 0]} receiveShadow>
          <circleGeometry args={[0.38, 24]} />
          <meshBasicMaterial color="#1c2420" transparent opacity={0.18} />
        </mesh>

        <group ref={pelvis} position={[0, 0.92, 0]}>
          {/* hips / pelvis block */}
          <mesh position={[0, -0.02, 0]} castShadow>
            <capsuleGeometry args={[0.16, 0.12, 4, 10]} />
            <meshStandardMaterial color={PANTS} roughness={0.85} />
          </mesh>

          <Leg side={-1} refs={leftLeg} />
          <Leg side={1} refs={rightLeg} />
        </group>

        <group ref={torso} position={[0, 0.95, 0]}>
          <mesh position={[0, 0.22, 0]} castShadow>
            <capsuleGeometry args={[0.2, 0.32, 6, 12]} />
            <meshStandardMaterial color={SHIRT} roughness={0.7} />
          </mesh>
          <mesh position={[0, 0.38, 0.02]} castShadow>
            <boxGeometry args={[0.36, 0.12, 0.28]} />
            <meshStandardMaterial color={SHIRT_DARK} roughness={0.75} />
          </mesh>

          <Arm side={-1} refs={leftArm} />
          <Arm side={1} refs={rightArm} />

          <group ref={head} position={[0, 0.58, 0]}>
            <mesh castShadow>
              <sphereGeometry args={[0.2, 20, 20]} />
              <meshStandardMaterial color={SKIN} roughness={0.55} />
            </mesh>
            <mesh position={[0, 0.1, -0.02]} castShadow>
              <sphereGeometry
                args={[0.195, 16, 12, 0, Math.PI * 2, 0, Math.PI * 0.55]}
              />
              <meshStandardMaterial color={HAIR} roughness={0.9} />
            </mesh>
            <mesh position={[-0.07, 0.02, 0.16]}>
              <sphereGeometry args={[0.028, 8, 8]} />
              <meshStandardMaterial color="#1c2420" />
            </mesh>
            <mesh position={[0.07, 0.02, 0.16]}>
              <sphereGeometry args={[0.028, 8, 8]} />
              <meshStandardMaterial color="#1c2420" />
            </mesh>
          </group>
        </group>
      </group>
    </group>
  );
}

function poseLeg(
  leg: LimbRefs,
  cycle: number,
  gait: number,
  run: number,
  air: number,
  crouch: number,
  _side: number,
) {
  if (!leg.hip.current || !leg.knee.current || !leg.foot.current) return;

  // 0..duty stance, then swing. Duty ~0.6 for a walk.
  const duty = 0.6 - run * 0.08;
  const inSwing = cycle > duty;
  const stanceT = inSwing ? 1 : cycle / duty;
  const swingT = inSwing ? (cycle - duty) / (1 - duty) : 0;

  const hipAmp = 0.55 + run * 0.25;
  const kneeSwing = 1.05 + run * 0.45;
  const idleBend = (1 - gait) * 0.06;

  let hipX = 0;
  let kneeX = idleBend;
  let footX = 0;

  if (air > 0.5) {
    hipX = -0.35;
    kneeX = 1.1;
    footX = 0.25;
  } else if (crouch < -0.02) {
    hipX = 0.35;
    kneeX = 0.85;
    footX = -0.2;
  } else if (gait > 0.01) {
    if (inSwing) {
      // Lift knee early, reach forward late in swing.
      const lift = Math.sin(swingT * Math.PI);
      hipX = THREE.MathUtils.lerp(-hipAmp * 0.35, hipAmp, swingT) * gait;
      kneeX = (0.2 + lift * kneeSwing) * gait + idleBend;
      footX = THREE.MathUtils.lerp(0.35, -0.25, swingT) * gait;
    } else {
      // Stance: load → extend. Heel strike has a soft knee.
      const load = Math.sin(stanceT * Math.PI);
      hipX = THREE.MathUtils.lerp(hipAmp, -hipAmp * 0.45, stanceT) * gait;
      kneeX = (0.12 + load * 0.22) * gait + idleBend;
      footX = THREE.MathUtils.lerp(-0.2, 0.3, stanceT) * gait;
    }
  }

  leg.hip.current.rotation.x = hipX;
  leg.knee.current.rotation.x = kneeX;
  leg.foot.current.rotation.x = footX;
}

function poseArm(
  arm: ArmRefs,
  cycle: number,
  gait: number,
  run: number,
  air: number,
  crouch: number,
  _side: number,
) {
  if (!arm.shoulder.current || !arm.elbow.current) return;

  const amp = 0.7 + run * 0.35;
  const swing = Math.sin(cycle * Math.PI * 2);
  let shoulderX = 0;
  let elbowX = 0.15;

  if (air > 0.5) {
    shoulderX = -0.5;
    elbowX = 0.9;
  } else if (crouch < -0.02) {
    shoulderX = 0.25;
    elbowX = 0.55;
  } else {
    shoulderX = gait * amp * swing;
    // Elbow bends more when the arm is forward.
    elbowX = 0.12 + gait * (0.35 + Math.max(0, swing) * 0.55);
  }

  arm.shoulder.current.rotation.x = shoulderX;
  arm.elbow.current.rotation.x = elbowX;
}

function Leg({ side, refs }: { side: number; refs: LimbRefs }) {
  return (
    <group ref={refs.hip} position={[side * 0.12, -0.08, 0]}>
      {/* thigh */}
      <mesh position={[0, -0.18, 0]} castShadow>
        <capsuleGeometry args={[0.075, 0.22, 4, 8]} />
        <meshStandardMaterial color={PANTS} roughness={0.85} />
      </mesh>
      <group ref={refs.knee} position={[0, -0.36, 0]}>
        {/* shin */}
        <mesh position={[0, -0.16, 0]} castShadow>
          <capsuleGeometry args={[0.065, 0.2, 4, 8]} />
          <meshStandardMaterial color={PANTS} roughness={0.85} />
        </mesh>
        <group ref={refs.foot} position={[0, -0.3, 0.02]}>
          <mesh position={[0, -0.02, 0.04]} castShadow>
            <boxGeometry args={[0.14, 0.08, 0.24]} />
            <meshStandardMaterial color={SHOE} roughness={0.9} />
          </mesh>
        </group>
      </group>
    </group>
  );
}

function Arm({ side, refs }: { side: number; refs: ArmRefs }) {
  return (
    <group ref={refs.shoulder} position={[side * 0.28, 0.32, 0]}>
      <mesh position={[0, -0.12, 0]} castShadow>
        <capsuleGeometry args={[0.055, 0.16, 4, 8]} />
        <meshStandardMaterial color={SHIRT} roughness={0.7} />
      </mesh>
      <group ref={refs.elbow} position={[0, -0.26, 0]}>
        <mesh position={[0, -0.1, 0]} castShadow>
          <capsuleGeometry args={[0.048, 0.14, 4, 8]} />
          <meshStandardMaterial color={SHIRT} roughness={0.7} />
        </mesh>
        <mesh position={[0, -0.22, 0]} castShadow>
          <sphereGeometry args={[0.055, 10, 10]} />
          <meshStandardMaterial color={SKIN} roughness={0.65} />
        </mesh>
      </group>
    </group>
  );
}
