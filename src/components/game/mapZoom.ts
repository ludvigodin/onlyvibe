import { ZOOM_DEFAULT } from "./wordCloudMath";

/** Shared zoom for the DOM map camera (wheel updates, World reads each frame). */
export const mapZoom = {
  value: ZOOM_DEFAULT,
};
