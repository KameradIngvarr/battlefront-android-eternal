import test from "node:test";
import assert from "node:assert/strict";
import * as THREE from "three";
import { ATMOSPHERE_QUALITIES, FOLIAGE_QUALITIES, PARTICLE_QUALITIES, PERFORMANCE_PRESETS, SHADOW_PRESETS, VIEW_DISTANCES } from "../src/settings.js";
import { Foliage } from "../src/foliage.js";
import { Effects } from "../src/effects.js";
import { Atmosphere } from "../src/atmosphere.js";
import { Snow } from "../src/snow.js";
import { Weather } from "../src/weather.js";
import { EnvironmentEffects } from "../src/environment-effects.js";
import { Debris } from "../src/debris.js";
import { packPointLights, setPointLightsEnabled } from "../src/point-lights.js";

test("lower view distance tiers, veryLow shadows, and ultraLow preset are defined cleanly", () => {
  assert.ok(VIEW_DISTANCES.veryLow.scale < VIEW_DISTANCES.low.scale);
  assert.ok(VIEW_DISTANCES.low.scale < VIEW_DISTANCES.medium.scale);
  assert.ok(VIEW_DISTANCES.medium.scale < VIEW_DISTANCES.original.scale);
  assert.equal(SHADOW_PRESETS.veryLow.cascades, 1);
  assert.equal(SHADOW_PRESETS.veryLow.size, 512);
  const u = PERFORMANCE_PRESETS.ultraLow.values;
  assert.equal(u.foliageDetail, "off");
  assert.equal(u.particleDetail, "veryLow");
  assert.equal(u.atmosphereEffects, "off");
  assert.equal(u.rainEffects, "off");
  assert.equal(u.environmentEffects, "off");
  assert.equal(u.dynamicLights, false);
  assert.equal(u.debrisEffects, false);
  assert.equal(u.viewDistance, "low");
});

test("foliageDetail off/low/medium/high scales visible patches and hides meshes when off (CPU & GPU)", () => {
  const classes = {
    grass: { base: "grasspatch", NumParticles: 6, BoxSize: [2, 2], MinSize: 0.4, MaxSize: 0.6, MaxDistance: 100 },
  };
  const instances = Array.from({ length: 40 }, (_, i) => ({
    class: "grass",
    matrix: new THREE.Matrix4().makeTranslation((i % 5) * 2 - 4, 0, -10 - Math.floor(i / 5) * 10).toArray(),
  }));
  const camera = new THREE.PerspectiveCamera(60, 1.5, 0.5, 200);
  camera.position.set(0, 2, 0);

  for (const gpu of [false, true]) {
    let level = "high";
    const f = new Foliage(new THREE.Scene(), { classes, instances }, {
      texture: () => new THREE.Texture(),
      nearEnd: () => 200,
      gpu,
      quality: () => FOLIAGE_QUALITIES[level],
    });
    const run = (mode) => {
      level = mode;
      f.update(1 / 60, camera);
      const batch = f.kinds.get("grass").batch;
      return { count: batch.count, visible: batch.mesh.visible };
    };
    const high = run("high");
    const med = run("medium");
    const low = run("low");
    const off = run("off");
    assert.ok(high.count > med.count && med.count > low.count && low.count > 0, `gpu=${gpu}: ${high.count} > ${med.count} > ${low.count} > 0`);
    assert.equal(off.count, 0);
    assert.equal(off.visible, false);
    const back = run("high");
    assert.equal(back.count, high.count);
    assert.equal(back.visible, true);
  }
});

test("particleDetail reduces burst count and culls distant bursts", () => {
  const burstDef = {
    startDelay: [0, 0],
    burstDelay: [0.01, 0.01],
    burstCount: [20, 20],
    maxParticles: [20, 20],
    size: [1, 1],
    color: { channels: [[255, 255], [255, 255], [255, 255], [255, 255]] },
    spawner: {
      shape: "box", box: [[-1, 1], [-1, 1], [-1, 1]], offset: [[0, 0], [0, 0], [0, 0]],
      positionScale: [0, 0], velocityScale: [1, 1], inheritVelocity: [0, 0],
      size: [1, 1], startRotation: [0, 0], rotationVelocity: [0, 0],
      color: { channels: [[255, 255], [255, 255], [255, 255], [255, 255]] }, fadeInTime: 0,
    },
    transformer: { lifetime: 2, position: [], size: [], color: [] },
    geometry: { type: "particle", texture: "smoke", blend: "normal" },
  };
  const camera = new THREE.PerspectiveCamera(60, 1.5, 0.5, 200);
  camera.position.set(0, 0, 0);
  let level = "high";
  const fx = new Effects(new THREE.Scene(), { boom: [burstDef] }, {
    texture: () => new THREE.Texture(),
    gpu: false,
    quality: () => PARTICLE_QUALITIES[level],
    nearEnd: () => 100,
  });

  const eHigh = fx.play("boom", new THREE.Vector3(0, 0, -10));
  fx.update(0.1, camera);
  assert.equal(eHigh.emitters[0].particles.length, 20);

  level = "veryLow";
  const eLow = fx.play("boom", new THREE.Vector3(0, 0, -10));
  fx.update(0.1, camera);
  assert.equal(eLow.emitters[0].particles.length, 5, "veryLow scales 20-particle burst to 5 and stops emitter");
  assert.equal(eLow.emitters[0].emitting, false);

  const eFar = fx.play("boom", new THREE.Vector3(0, 0, -90));
  fx.update(0.1, camera);
  assert.equal(eFar.emitters[0].particles.length, 0, "veryLow culls bursts beyond 45% nearEnd");
});

test("atmosphereEffects off/low/high controls Atmosphere and Snow", () => {
  const camera = new THREE.PerspectiveCamera(60, 1.5, 0.5, 200);
  camera.position.set(0, 5, 0);

  let level = "high";
  const atmo = new Atmosphere({
    data: {
      fogCloud: { texture: "fog", color: [200, 200, 200, 128], range: [5, 120], cell: 128, density: 40, size: 12, height: 2, velocity: [1, 0], rotation: 0 },
    },
    scene: new THREE.Scene(),
    collision: { ground: (_x, _z, _y, out) => { out.height = 0; return out; } },
    texture: () => new THREE.Texture(),
    quality: () => ATMOSPHERE_QUALITIES[level],
  });
  atmo.update(1 / 60, camera);
  const fullFog = atmo.stats.fog;
  assert.ok(fullFog > 0);
  level = "low";
  atmo.update(1 / 60, camera);
  assert.ok(atmo.stats.fog < fullFog && atmo.stats.fog > 0);
  level = "off";
  atmo.update(1 / 60, camera);
  assert.equal(atmo.stats.fog, 0);
  assert.equal(atmo.fog.batch.mesh.visible, false);

  level = "high";
  const snow = new Snow({
    data: { precipitation: { ParticleDensity: [40], Range: [20] } },
    scene: new THREE.Scene(),
    collision: { cast: () => null },
    texture: () => new THREE.Texture(),
    quality: () => ATMOSPHERE_QUALITIES[level],
  });
  snow.update(1 / 60, camera);
  const fullFlakes = snow.stats.flakes;
  assert.ok(fullFlakes > 0);
  level = "low";
  snow.update(1 / 60, camera);
  assert.ok(snow.stats.flakes < fullFlakes && snow.stats.flakes > 0);
  level = "off";
  snow.update(1 / 60, camera);
  assert.equal(snow.stats.flakes, 0);
  assert.equal(snow.mesh.visible, false);
  snow.dispose();
  atmo.dispose();
});

test("rainEffects off hides rain and skips updates; environmentEffects off stops ambient sources", () => {
  let rainMode = "classic", listener = null;
  const scene = new THREE.Scene(), camera = new THREE.PerspectiveCamera();
  camera.position.set(0, 5, 0);
  const weather = new Weather({
    data: { precipitation: { ParticleDensity: [128], Range: [12] } },
    scene,
    collision: { cast: () => null },
    settings: { get: () => rainMode, onChange: (fn) => { listener = fn; return () => {}; } },
  });
  weather.update(1 / 60, camera);
  assert.equal(weather.mesh.visible, true);
  rainMode = "off";
  listener("rainEffects");
  weather.update(1 / 60, camera);
  assert.equal(weather.count, 0);
  assert.equal(weather.mesh.visible, false);
  weather.dispose();

  let envMode = "classic";
  const env = new EnvironmentEffects({
    graphics: { scene: new THREE.Scene() },
    settings: { get: () => envMode },
    data: {
      basins: [],
      effects: { torch: [{ startDelay: [0, 0], burstDelay: [0.1, 0.1], burstCount: [2, 2], maxParticles: [-1, -1], size: [1, 1], color: { channels: [[255, 255], [255, 255], [255, 255], [255, 255]] }, spawner: { shape: "box", box: [[0, 0], [0, 0], [0, 0]], offset: [[0, 0], [0, 0], [0, 0]], positionScale: [0, 0], velocityScale: [0, 0], inheritVelocity: [0, 0], size: [1, 1], startRotation: [0, 0], rotationVelocity: [0, 0], color: { channels: [[255, 255], [255, 255], [255, 255], [255, 255]] }, fadeInTime: 0 }, transformer: { lifetime: 1, position: [], size: [], color: [] }, geometry: { type: "particle", texture: "t", blend: "normal" } }] },
      instances: [{ effect: "torch", matrix: new THREE.Matrix4().makeTranslation(0, 5, -10).toArray() }],
    },
    texture: () => new THREE.Texture(),
    model: () => null,
  });
  env.update(1 / 60, camera);
  assert.equal(env.stats.activeSources, 1);
  envMode = "off";
  env.update(1 / 60, camera);
  assert.equal(env.stats.activeSources, 0);
  assert.equal(env.stats.classicParticles, 0);
  env.dispose();
});

test("dynamicLights toggle gates point-light packing and debrisEffects toggle gates debris spawning", () => {
  const scene = new THREE.Scene(), camera = new THREE.PerspectiveCamera(60, 1, 0.5, 100);
  const light = new THREE.PointLight(0xffffff, 2, 20);
  light.position.set(0, 0, -5);
  scene.add(light);
  scene.updateMatrixWorld(true);
  camera.updateMatrixWorld(true);

  setPointLightsEnabled(true);
  assert.equal(packPointLights(scene, camera).count, 1);
  setPointLightsEnabled(false);
  assert.equal(packPointLights(scene, camera).count, 0);
  setPointLightsEnabled(true);

  let debrisEnabled = false;
  const debrisScene = new THREE.Scene();
  const debris = new Debris({
    scene: debrisScene,
    collision: { cast: () => null },
    effects: { play: () => null },
    model: () => () => new THREE.Group(),
    enabled: () => debrisEnabled,
  });
  const bone = new THREE.Object3D();
  debris.blowApart([{ ChunkGeometryName: "part", ChunkNodeName: "root", ChunkSpeed: 5 }], { root: bone }, new THREE.Vector3(), new THREE.Vector3(), -10);
  assert.equal(debris.pieces.length, 0);
  debrisEnabled = true;
  debris.blowApart([{ ChunkGeometryName: "part", ChunkNodeName: "root", ChunkSpeed: 5 }], { root: bone }, new THREE.Vector3(), new THREE.Vector3(), -10);
  assert.equal(debris.pieces.length, 1);
});
