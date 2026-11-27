export function movementKeys(x, y, mode = "infantry") {
  const keys = [];
  if (Math.abs(y) >= 13) keys.push(y < 0 ? "KeyW" : "KeyS");
  const lateral = mode === "ground" || mode === "flight"
    ? Math.abs(x) >= 20 && Math.abs(x) > Math.abs(y) * 0.55
    : Math.abs(x) >= 13;
  if (lateral) keys.push(x < 0 ? "KeyA" : "KeyD");
  return keys;
}

export function touchLookScale(mode = "infantry", kind = "look") {
  const modeScale = mode === "flight" ? 0.55 : mode && mode !== "infantry" ? 0.75 : 1;
  const fireScale = kind === "fire" && mode && mode !== "infantry" ? 0.65 : 1;
  return modeScale * fireScale;
}
