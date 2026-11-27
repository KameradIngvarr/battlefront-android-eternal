import assert from "node:assert/strict";
import test from "node:test";
import * as THREE from "three";
import { fixture } from "./flight-fixture.js";
import { VehicleCamera, VehicleDriver } from "../src/vehicles.js";
import { predictVehicle } from "../src/runtime/vehicle-prediction.js";
import { networkVehicleInput } from "../src/runtime/network-vehicle.js";
import { CommandControls } from "../src/runtime/commands.js";
import { Settings } from "../src/settings.js";
import { controlsPage } from "../src/menus/option-pages.js";
import { ScreenStack } from "../src/menus/stack.js";
import { movementKeys, touchLookScale } from "../src/android/touch-math.js";

test("ground chase camera orbits with player aim so reticle stays centered at 90 and 180 degrees and during strafe", () => {
  const { v, c } = fixture();
  v.flying = false;
  v.repulsor = true;
  v.walking = false;
  v.driver = {};
  v.seatIndex = 0;
  v.yaw = 0;
  v.root.rotation.set(0, 0, 0);
  v.position.set(10, 2, 20);
  v.visual.copy(v.position);
  v.velocity.set(14, 0, 0); // hard lateral strafe must not twist camera away from aim

  const cam = new THREE.PerspectiveCamera(70, 16 / 9, 0.1, 1000);
  const view = new VehicleCamera(cam, c);

  for (const [aimYaw, aimPitch] of [[0, 0], [Math.PI / 2, 0], [-Math.PI / 2, 0.25], [Math.PI, -0.2]]) {
    v.seats[0].aimYaw = aimYaw;
    v.seats[0].pitch = aimPitch;
    const dir = new THREE.Vector3(
      Math.sin(aimYaw) * Math.cos(aimPitch),
      Math.sin(aimPitch),
      Math.cos(aimYaw) * Math.cos(aimPitch),
    );
    view.previewDirection = dir;
    view.update(v, 1 / 60, false);

    // Project distant aim point onto screen NDC: must stay horizontally centered and comfortably on-screen.
    const aimPoint = v.seatEye(0, new THREE.Vector3(), true).addScaledVector(dir, 300);
    const ndc = aimPoint.clone().project(cam);
    assert.ok(ndc.z > -1 && ndc.z < 1, `aim point in front of camera for yaw=${aimYaw}`);
    assert.ok(Math.abs(ndc.x) < 0.05, `reticle stays horizontally centered (ndc.x=${ndc.x}) for yaw=${aimYaw}`);
    assert.ok(Math.abs(ndc.y) < 0.55, `reticle stays vertically framed (ndc.y=${ndc.y}) for pitch=${aimPitch}`);
  }
});

test("walker seatChase orbits around walker center when aiming sideways instead of swinging behind hull legs", () => {
  const { v, c } = fixture();
  v.flying = false;
  v.walking = true;
  v.driver = {};
  v.seatIndex = 0;
  v.yaw = 0;
  v.position.set(0, 0, 0);
  v.visual.set(0, 0, 0);
  v.seats[0].view.center.set(0, 8, -7);
  v.seats[0].view.offset.set(0, 1, 6);
  v.seats[0].view.tilt = 0.08;

  const cam = new THREE.PerspectiveCamera(60, 16 / 9, 0.1, 1000);
  const view = new VehicleCamera(cam, c);

  // Look 90 degrees left (+X) while walker legs still face +Z (yaw = 0).
  v.seats[0].aimYaw = Math.PI / 2;
  v.seats[0].pitch = 0;
  view.previewDirection = new THREE.Vector3(1, 0, 0);
  view.update(v, 1 / 60, false);

  // Camera should sit behind the +X aim (negative X, near Z = 0) with walker body directly ahead.
  assert.ok(cam.position.x < -10, `camera orbits behind +X aim (x=${cam.position.x})`);
  assert.ok(Math.abs(cam.position.z) < 1e-5, `camera stays centered on walker axis (z=${cam.position.z})`);
  const walkerChest = new THREE.Vector3(0, 7, 0).project(cam);
  assert.ok(Math.abs(walkerChest.x) < 0.05, `walker stays centered horizontally in view (ndc.x=${walkerChest.x})`);
});

test("human ground steering dampens excessive turn rate while preserving exact prediction parity at 60 Hz and 30 Hz", () => {
  const botHull = fixture().v;
  const humanHull = fixture().v;
  for (const v of [botHull, humanHull]) {
    v.flying = false;
    v.repulsor = true;
    v.turnRate = 2.6;
    v.yaw = 0;
    v.rotation = new THREE.Euler();
  }
  botHull.driver = null;
  botHull.seats[0].lease = { human: false, unit: { networkHuman: false }, input: { turn: 0, pitch: 0 } };
  botHull.seats[0].aimYaw = 0.25;

  humanHull.driver = {};
  humanHull.seats[0].aimYaw = 0.25;

  for (let i = 0; i < 15; i++) {
    botHull.tick(1 / 60, {});
    humanHull.tick(1 / 60, {});
  }
  assert.ok(humanHull.yaw > 0 && humanHull.yaw < botHull.yaw * 0.75,
    `human turn (${humanHull.yaw}) is calmer than raw bot turn (${botHull.yaw})`);

  // Verify authoritative networkHuman and client predictVehicle agree bit-for-bit at 60 Hz and 30 Hz.
  for (const stride of [1, 2]) {
    const auth = fixture().v;
    const client = fixture().v;
    for (const v of [auth, client]) {
      v.flying = false;
      v.repulsor = true;
      v.turnRate = 2.4;
      v.rotation = new THREE.Euler();
    }
    auth.driver = null;
    auth.seats[0].lease = { human: false, unit: { networkHuman: true }, input: { turn: 0, pitch: 0 } };
    const controls = new CommandControls();
    const step = stride >= 2 ? 1 / 60 : 1 / 120;
    const count = 20;
    const pending = Array.from({ length: count }, (_, i) => ({
      tick: (i + 1) * stride,
      sequence: i + 1,
      epoch: 1,
      generation: 1,
      down: ["KeyW"],
      actions: [],
      look: [[180, -30]],
      flightSettings: { sensitivity: 0.8, invert: false },
      mouseScale: 0.7,
    }));
    for (const c of pending) {
      controls.accept(c);
      const input = networkVehicleInput(auth, 0, controls, c);
      auth.tick(step, input);
      auth.tick(step, input);
    }
    const predicted = predictVehicle(client, pending, 0, 1, [], stride);
    assert.ok(predicted.position.distanceTo(auth.position) < 1e-8, `stride=${stride} position parity`);
    assert.ok(Math.abs(predicted.yaw - auth.yaw) < 1e-8, `stride=${stride} yaw parity`);
    assert.ok(Math.abs(predicted.yawRate - auth.yawRate) < 1e-8, `stride=${stride} yawRate parity`);
  }
});

test("vehicle driver zoom narrows FOV smoothly and resets on seat or vehicle change", () => {
  const { system, v, c } = fixture();
  v.flying = false;
  v.repulsor = true;
  const cam = new THREE.PerspectiveCamera(70, 16 / 9, 0.1, 1000);
  const driver = new VehicleDriver({
    vehicles: system,
    camera: cam,
    collision: c,
    combat: {},
    soldier: { position: new THREE.Vector3(), velocity: new THREE.Vector3() },
    actor: { root: new THREE.Group(), byName: {} },
    animator: {},
  });
  driver.vehicle = v;
  v.driver = driver.soldier;
  v.seatIndex = 0;

  driver.updateCamera(1 / 60, false);
  const normalFov = cam.fov;
  assert.equal(driver.toggleZoom(), true);
  for (let i = 0; i < 30; i++) driver.updateCamera(1 / 60, false);
  assert.ok(cam.fov < normalFov * 0.65, `zoomed FOV (${cam.fov}) narrowed from ${normalFov}`);

  // Seat change resets zoom automatically (including replica seat switches).
  v.seatIndex = 1;
  driver.syncZoom();
  assert.equal(driver.zoomed, false);
});

test("touch movementKeys widens forward corridor in ground and flight modes while keeping infantry unchanged", () => {
  assert.deepEqual(movementKeys(15, -35), ["KeyW", "KeyD"], "infantry keeps diagonal strafe");
  assert.deepEqual(movementKeys(15, -35, "ground"), ["KeyW"], "ground ignores slight thumb drift while pushing forward");
  assert.deepEqual(movementKeys(15, -35, "flight"), ["KeyW"], "flight avoids accidental roll while pushing throttle");
  assert.deepEqual(movementKeys(26, -30, "ground"), ["KeyW", "KeyD"], "ground accepts deliberate diagonal turn/strafe");
  assert.deepEqual(movementKeys(-24, 0, "ground"), ["KeyA"], "ground accepts pure lateral steer");
  assert.equal(touchLookScale("infantry", "look"), 1);
  assert.ok(touchLookScale("ground", "look") < 1 && touchLookScale("flight", "look") < touchLookScale("ground", "look"));
  assert.ok(touchLookScale("ground", "fire") < touchLookScale("ground", "look"));
});

test("controls page exposes VEHICLE SENSITIVITY on VEHICLE tab while keeping INFANTRY and STARFIGHTER tabs clean", () => {
  const settings = new Settings();
  assert.equal(settings.vehicleScale, 0.7);
  const stack = new ScreenStack({ theme: { draw() {}, hit: () => null }, sound: () => {} });
  const page = controlsPage({ settings, strings: {} });
  stack.push(page);
  const ids = () => page.widget("rows").rows.map((r) => r.id);
  const tabs = page.widget("tabs");

  assert.deepEqual(ids(), ["mouseSensitivity", "invertMouse"]);
  tabs.choose(1, page);
  assert.deepEqual(ids(), ["vehicleSensitivity", "invertMouse"]);
  tabs.choose(2, page);
  assert.deepEqual(ids(), ["flightSensitivity", "flightInvertY", "flightResponseCurve"]);
});
