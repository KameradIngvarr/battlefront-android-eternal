import assert from "node:assert/strict";
import test from "node:test";
import { Controls } from "../src/input.js";
import { discreteActions } from "../src/runtime/network-inputs.js";

test("touch actions and holds use the ordinary world command, with bindings kept independent", () => {
  const original = { window: globalThis.window, document: globalThis.document };
  globalThis.window = new EventTarget();
  globalThis.document = new EventTarget();
  try {
    const controls = new Controls(new EventTarget(), {
      pointerLock: false,
      bindings: { "axes.forward+": ["KeyP"], "holds.firePrimary": ["KeyH"] },
    });
    controls.touchDown.add("KeyW");
    controls.touchDown.add("Mouse0");
    controls.queued.add("firePrimary");
    controls.queued.add("jump");
    controls.look(12, -4);
    const touch = controls.command(1, 0, 0);
    assert.deepEqual(touch.down, ["KeyW", "Mouse0"]);
    assert.deepEqual(touch.actions, ["firePrimary", "jump"]);
    assert.deepEqual(touch.look, [[12, -4]]);
    assert.deepEqual(discreteActions(touch), ["jump"]);
    assert.deepEqual(controls.command(2, 0, 0).actions, []);
    controls.clear();
    const cleared = controls.command(3, 0, 0);
    assert.deepEqual([cleared.down, cleared.actions, cleared.look], [[], [], []]);
  } finally {
    for (const [key, value] of Object.entries(original)) {
      if (value === undefined) delete globalThis[key];
      else globalThis[key] = value;
    }
  }
});
