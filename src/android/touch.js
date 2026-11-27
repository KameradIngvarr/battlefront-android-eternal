import "./touch.css";
import { movementKeys, touchLookScale } from "./touch-math.js";

export { movementKeys, touchLookScale };

const infantry = [
  ["FIRE", "firePrimary", "Mouse0"], ["ALT FIRE", "fireSecondary", "Mouse2"],
  ["USE", "use"], ["JUMP", "jump", "Space"], ["CROUCH", "crouch"], ["PRONE", "prone"],
  ["RELOAD", "reload"], ["WEAPON", "nextPrimary"], ["SECONDARY", "nextSecondary"],
  ["ZOOM", "zoom"], ["CAMERA", "perspective"],
];
const ground = [
  ["FIRE", "firePrimary", "Mouse0"], ["ALT FIRE", "fireSecondary", "Mouse2"],
  ["EXIT", "use"], ["BRAKE", null, "Space"], ["SEAT", "nextPrimary"],
  ["ZOOM", "zoom"], ["CAMERA", "perspective"],
];
const flight = [
  ["FIRE", "firePrimary", "Mouse0"], ["ALT FIRE", "fireSecondary", "Mouse2"],
  ["EXIT", "use"], ["TAKEOFF / LAND", "takeoff"], ["SEAT", "nextPrimary"],
  ["BOOST", null, "ShiftLeft"], ["TARGET", "targetLock"], ["CAMERA", "perspective"],
];
const turret = ground.filter(([label]) => label !== "BRAKE" && label !== "SEAT");
const flightSeat = flight.filter(([label]) => label !== "TAKEOFF / LAND" && label !== "BOOST");
const layouts = { infantry, ground, flight, turret, flightSeat, groundSeat: ground.filter(([label]) => label !== "BRAKE") };
const combatSlots = {
  "FIRE": "fire", "ALT FIRE": "alt", "USE": "use", "EXIT": "use",
  "ZOOM": "aim", "TARGET": "aim", "CROUCH": "stance", "BOOST": "stance",
  "RELOAD": "reload", "JUMP": "jump", "BRAKE": "jump", "TAKEOFF / LAND": "jump",
};
const utilitySlots = { PRONE: "prone", WEAPON: "weapon", SEAT: "weapon", SECONDARY: "secondary", CAMERA: "camera" };

export function createTouchControls(controls, pause, onLayout) {
  const root = document.createElement("div");
  root.className = "bfe-touch";
  root.hidden = true;
  root.setAttribute("aria-label", "Battle touch controls");
  const move = document.createElement("div");
  move.className = "bfe-touch-move";
  const moveLabel = document.createElement("span");
  const stick = document.createElement("span");
  stick.className = "bfe-touch-stick";
  stick.setAttribute("aria-hidden", "true");
  move.append(moveLabel, stick);
  const look = document.createElement("div");
  look.className = "bfe-touch-look";
  const actions = document.createElement("div");
  actions.className = "bfe-touch-actions";
  const utilities = document.createElement("div");
  utilities.className = "bfe-touch-utilities";
  const leftDeck = document.createElement("div");
  leftDeck.className = "bfe-touch-left";
  leftDeck.append(move, utilities);
  const pauseButton = document.createElement("button");
  pauseButton.className = "bfe-touch-pause";
  pauseButton.textContent = "Ⅱ";
  pauseButton.setAttribute("aria-label", "Pause");
  pauseButton.addEventListener("click", pause);
  root.append(look, leftDeck, actions, pauseButton);
  document.body.append(root);

  function reportLayout() {
    if (root.hidden) return;
    const { width, height } = root.getBoundingClientRect();
    const left = leftDeck.getBoundingClientRect();
    const right = actions.getBoundingClientRect();
    onLayout?.({
      top: Math.min(left.top, right.top) / height,
      bottom: right.bottom / height,
      left: left.right / width,
      right: right.left / width,
      insetLeft: left.left / width,
    });
  }
  const observer = new ResizeObserver(reportLayout);
  observer.observe(leftDeck);
  observer.observe(actions);
  observer.observe(root);

  const gestures = new Map();
  let mode = null, mount = null, seat = null;
  function moveStick(dx = 0, dy = 0) {
    const length = Math.hypot(dx, dy);
    const scale = length > 27 ? 27 / length : 1;
    stick.style.translate = (dx * scale) + "px " + (dy * scale) + "px";
  }
  function syncHeld() {
    controls.touchDown.clear();
    for (const gesture of gestures.values()) {
      for (const key of gesture.keys) controls.touchDown.add(key);
    }
  }

  function begin(event, kind, keys = [], action = null) {
    if (root.hidden || !controls.enabled || event.button !== 0 ||
        [...gestures.values()].some((gesture) => gesture.node === event.currentTarget)) return;
    event.preventDefault();
    const node = event.currentTarget;
    node.setPointerCapture(event.pointerId);
    gestures.set(event.pointerId, { kind, node, keys, x: event.clientX, y: event.clientY });
    if (action) controls.queued.add(action);
    syncHeld();
  }

  move.addEventListener("pointerdown", (event) => begin(event, "move"));
  look.addEventListener("pointerdown", (event) => begin(event, "look"));
  root.addEventListener("pointermove", (event) => {
    const gesture = gestures.get(event.pointerId);
    if (!gesture) return;
    const dx = event.clientX - gesture.x, dy = event.clientY - gesture.y;
    if (gesture.kind === "move") {
      gesture.keys = movementKeys(dx, dy, mode || "infantry");
      moveStick(dx, dy);
      syncHeld();
    } else if (gesture.kind === "look" || gesture.kind === "fire") {
      gesture.x = event.clientX;
      gesture.y = event.clientY;
      const scale = touchLookScale(mode || "infantry", gesture.kind);
      controls.look(dx * scale, dy * scale);
      if (gesture.kind === "fire") {
        gesture.node.style.translate = `${event.clientX - gesture.startX}px ${event.clientY - gesture.startY}px`;
      }
    }
  });
  root.addEventListener("pointerup", (event) => {
    if (gestures.get(event.pointerId)?.kind === "fire") gestures.get(event.pointerId).node.style.translate = "";
    if (gestures.get(event.pointerId)?.kind === "move") moveStick();
    if (gestures.delete(event.pointerId)) syncHeld();
  });
  for (const type of ["pointercancel", "lostpointercapture"]) {
    root.addEventListener(type, (event) => {
      if (gestures.has(event.pointerId)) controls.clear();
    });
  }
  window.addEventListener("resize", () => controls.clear());

  return {
    reset() {
      const captured = [...gestures];
      gestures.clear();
      moveStick();
      for (const [id, { node }] of captured) {
        node.style.translate = "";
        if (node.hasPointerCapture(id)) node.releasePointerCapture(id);
      }
      syncHeld();
    },
    update(nextMode, nextMount = null, nextSeat = null) {
      if (mode === nextMode && mount === nextMount && seat === nextSeat) return;
      controls.clear();
      const layoutChanged = mode !== nextMode;
      mode = nextMode;
      mount = nextMount;
      seat = nextSeat;
      root.hidden = !mode;
      move.hidden = mode === "turret" || mode === "groundSeat" || mode === "flightSeat";
      moveLabel.textContent = mode === "flight" ? "THROTTLE / ROLL" : "MOVE";
      move.setAttribute("aria-label", moveLabel.textContent);
      if (!mode || !layoutChanged) return;
      actions.replaceChildren();
      utilities.replaceChildren();
      for (const [label, action, key] of layouts[mode]) {
        const button = document.createElement("button");
        button.type = "button";
        button.textContent = label === "SECONDARY" ? "2ND" : label;
        if (label === "SECONDARY") button.setAttribute("aria-label", "Switch secondary weapon");
        button.addEventListener("pointerdown", (event) => {
          begin(event, label === "FIRE" ? "fire" : "button", key ? [key] : [], action);
          const gesture = gestures.get(event.pointerId);
          if (gesture && label === "FIRE") { gesture.startX = event.clientX; gesture.startY = event.clientY; }
        });
        const slot = combatSlots[label];
        button.dataset.slot = slot || utilitySlots[label];
        (slot ? actions : utilities).append(button);
      }
      const fireButton = document.createElement("button");
      fireButton.type = "button";
      fireButton.dataset.slot = "fireFixed";
      fireButton.textContent = "FIRE";
      fireButton.setAttribute("aria-label", "Fire without camera movement");
      fireButton.addEventListener("pointerdown", event => begin(event, "button", ["Mouse0"], "firePrimary"));
      actions.append(fireButton);
      utilities.hidden = !utilities.childElementCount;
      reportLayout();
    },
  };
}
