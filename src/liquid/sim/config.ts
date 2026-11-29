import {
  WORLD_PX,
  ZOOM_DEFAULT,
  ZOOM_MAX,
  ZOOM_MIN,
} from "../../components/game/wordCloudMath";

export type MotionConfig = {
  /** Target travel speed in CSS px/s at zoom 1. */
  travelSpeedCss: number;
  velocityResponse: number;
  deadZoneCss: number;
  breathingAmplitude: number;
  breathingFrequency: number;
  maxStretch: number;
  attractionRange: number;
  attractionAccel: number;
  absorptionDurationMin: number;
  absorptionDurationMax: number;
  /** Seconds after absorb latch before apply fires (cancel window). */
  absorbCancelWindow: number;
  backgroundDepths: [number, number, number];
  fixedDt: number;
  maxCatchUpSteps: number;
  worldPx: number;
  zoomMin: number;
  zoomMax: number;
  zoomDefault: number;
  fieldInternalScale: number;
  maxVisibleBlobs: number;
};

export const DEFAULT_MOTION: MotionConfig = {
  travelSpeedCss: 120,
  velocityResponse: 6,
  deadZoneCss: 12,
  breathingAmplitude: 0.035,
  breathingFrequency: 0.3,
  maxStretch: 1.25,
  attractionRange: 65 / WORLD_PX, // plan used world units; convert from ~65 CSS-ish
  attractionAccel: 100 / WORLD_PX,
  absorptionDurationMin: 0.8,
  absorptionDurationMax: 1.4,
  absorbCancelWindow: 0.35,
  backgroundDepths: [0.35, 0.65, 0.9],
  fixedDt: 1 / 60,
  maxCatchUpSteps: 5,
  worldPx: WORLD_PX,
  zoomMin: ZOOM_MIN,
  zoomMax: ZOOM_MAX,
  zoomDefault: ZOOM_DEFAULT,
  fieldInternalScale: 0.75,
  maxVisibleBlobs: 40,
};

/** Attraction range in world units (tuned for existing world scale). */
export const ATTRACTION_RANGE_WORLD = 6.5;
export const ATTRACTION_ACCEL_WORLD = 18;
export const CONTACT_GAP = 0.15;
