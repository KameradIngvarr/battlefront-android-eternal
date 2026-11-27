import test from 'node:test';
import assert from 'node:assert/strict';
import { Vector3 } from 'three';
import { flightAcceptance } from './flight-acceptance.js';
import { fixture } from './flight-fixture.js';
import { Units } from '../src/registry.js';
import { updateFlightTarget } from '../src/flight/targeting.js';

test('flight acceptance: takeoff, maneuvering, collision, landing, targeting and frame-rate parity', () => {
  const results = flightAcceptance();
  assert.equal(results.length,14);
  for (const result of results) assert.equal(result.status,'pass',`${result.name}: ${JSON.stringify(result.detail)}`);
});

test('flight targeting rejects friendly and occluded targets before choosing a visible enemy', () => {
  const { v, system } = fixture();
  const units = system.units = new Units();
  system.flightAssists = true;
  units.add({ alive: true, team: v.team, position: v.position.clone().add(new Vector3(0, 0, 50)) });
  units.add({ alive: true, team: 0, position: v.position.clone().add(new Vector3(0, 0, 50)) });
  units.add({ alive: true, team: 2, position: v.position.clone().add(new Vector3(.5, 0, 50)) });
  const visible = units.add({ alive: true, team: 2, position: v.position.clone().add(new Vector3(1, 0, 50)) });
  units.add({ alive: true, team: 2, position: v.position.clone().add(new Vector3(2, 0, 50)) });
  const directions = [];
  system.collision.cast = (_from, direction) => {
    directions.push(direction.x);
    return direction.x < .015 ? { body: null, distance: 20 } : null;
  };
  updateFlightTarget(v, 1 / 60, true);
  assert.equal(v.flightAssistId, visible.id);
  assert.equal(v.flightLockId, visible.id);
  assert.ok(directions.length > 0 && directions.every(x => x > 0 && x < .03));
});
