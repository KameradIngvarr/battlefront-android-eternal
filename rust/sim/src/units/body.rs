//! What other parts of the battle ask of a unit's body between its ticks
//!: a player's mouse look, the aim's
//! pitch range, a droideka's shield (toggled by its secondary trigger,
//! taking damage first), its guns in turn and where it sees from, and a
//! body's spawn.

use super::shapes::{arr, v3};
use super::world::UnitsWorld;
use crate::gen::{Air, Droideka, LastGun, Posture, Soldier};
use crate::rig::droideka::DroidekaRig;
use three::{clamp, Vector3};

/// ENGINE: the mouse's counts per radian per unit of
/// MaxTurnSpeed, the rate a mouse may ask for (in stick units), and the
/// prone pitch limit.
const LOOK_SCALE: f64 = 2048.0;
const LOOK_CLAMP: f64 = 16.0;
const PRONE_PITCH: f64 = 0.4;
const DOWN: Vector3 = Vector3 { x: 0.0, y: -1.0, z: 0.0 };

const SPAWN_RINGS: [f64; 5] = [0.75, 1.5, 2.25, 3.0, 4.0];

/// Resolves a floor point around `(x, y, z)` whose unit collision spheres do not
/// overlap solid world geometry, preventing spawns inside walls, props, or under overhangs.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_clear_spawn_with<C: ?Sized>(
    ctx: &mut C,
    x: f64,
    y: f64,
    z: f64,
    yaw: f64,
    radius: f64,
    forward_offset: f64,
    mut cast: impl FnMut(&mut C, &Vector3, &Vector3, f64) -> Option<super::world::CastHit>,
    mut overlaps: impl FnMut(&mut C, [f64; 3], f64) -> bool,
) -> ([f64; 3], bool) {
    let mut probe_floor = |c: &mut C, cx: f64, cy: f64, cz: f64| -> Option<f64> {
        let high = cast(c, &Vector3 { x: cx, y: cy + 1.5, z: cz }, &DOWN, 50.0);
        if let Some(hit) = &high {
            if hit.normal.y >= 0.5 && hit.distance >= 0.25 {
                return Some(hit.point.y);
            }
        }
        let low = cast(c, &Vector3 { x: cx, y: cy + 0.65, z: cz }, &DOWN, 50.0);
        if let Some(hit) = &low {
            if hit.normal.y >= 0.5 {
                return Some(hit.point.y);
            }
        }
        None
    };

    let (sy, cy_ang) = v8math::sin_cos(yaw);
    let fx = sy * forward_offset;
    let fz = cy_ang * forward_offset;
    let mut is_clear = |c: &mut C, cx: f64, fy: f64, cz: f64| -> bool {
        !overlaps(c, [cx + fx, fy + 0.72, cz + fz], radius)
            && !overlaps(c, [cx + fx, fy + 1.48, cz + fz], radius)
            && (forward_offset <= 0.0
                || !overlaps(c, [cx, fy + 0.72, cz], (radius - 0.05).max(0.35)))
    };

    let origin_fy = probe_floor(ctx, x, y, z);
    if let Some(fy) = origin_fy {
        if is_clear(ctx, x, fy, z) {
            return ([x, fy, z], true);
        }
    }

    for &dist in &SPAWN_RINGS {
        for k in 0..8 {
            let angle = yaw + (k as f64) * std::f64::consts::FRAC_PI_4;
            let (sa, ca) = v8math::sin_cos(angle);
            let cx = x + sa * dist;
            let cz = z + ca * dist;
            if let Some(fy) = probe_floor(ctx, cx, y, cz) {
                if (fy - y).abs() <= 2.5 && is_clear(ctx, cx, fy, cz) {
                    return ([cx, fy, cz], true);
                }
            }
        }
    }

    if let Some(fy) = origin_fy {
        return ([x, fy, z], true);
    }
    let raw = cast(ctx, &Vector3 { x, y: y + 1.5, z }, &DOWN, 50.0);
    match raw {
        Some(hit) => ([x, hit.point.y, z], true),
        None => ([x, y, z], false),
    }
}

impl Soldier {
    /// `mode.turn` (MODES): the posture's turn scale.
    pub fn mode_turn(&self) -> f64 {
        match self.air {
            Some(Air::Jet) => 1.0,
            Some(_) => 0.5,
            None if self.dive != 0.0 && !self.dive.is_nan() => 0.6,
            None => match self.posture {
                Posture::Stand | Posture::Crouch => 1.0,
                Posture::Prone => 0.5,
            },
        }
    }

    /// pitchRange(): prone on the ground, ±0.4; else the class's limits.
    pub fn pitch_range(&self) -> [f64; 2] {
        if self.posture == Posture::Prone && self.air.is_none() {
            return [-PRONE_PITCH, PRONE_PITCH];
        }
        self.pitch_limits
    }

    /// look(dx, dy, sensitivity, invert): mouse look in raw
    /// counts, the rate a tick may take capped.
    pub fn look(&mut self, dx: f64, dy: f64, sensitivity: f64, invert: bool) {
        self.look_scaled(dx, dy, sensitivity, invert, self.mode_turn());
    }

    /// `look` with an explicit yaw turn multiplier (2005 class `ControlSpeed`
    /// turn column and active combo `TurnFactor`).
    pub fn look_scaled(&mut self, dx: f64, dy: f64, sensitivity: f64, invert: bool, turn_scale: f64) {
        if self.lock > 0.0 {
            return;
        }
        let cap = LOOK_CLAMP * LOOK_SCALE * self.tick_length;
        let x = clamp(self.look_x + dx * sensitivity, -cap, cap);
        let y = clamp(self.look_y + (if invert { dy } else { -dy }) * sensitivity, -cap, cap);
        let rate = self.max_turn / LOOK_SCALE;
        self.aim_yaw -= (x - self.look_x) * rate * turn_scale;
        self.aim_pitch += (y - self.look_y) * rate;
        self.look_x = x;
        self.look_y = y;
        let [low, high] = self.pitch_range();
        self.aim_pitch = clamp(self.aim_pitch, low, high);
    }

    /// lookRaw(dx, dy, sensitivity, invert): pointer counts
    /// as displacement, uncapped.
    pub fn look_raw(&mut self, dx: f64, dy: f64, sensitivity: f64, invert: bool) {
        self.look_raw_scaled(dx, dy, sensitivity, invert, self.mode_turn());
    }

    /// `look_raw` with an explicit yaw turn multiplier.
    pub fn look_raw_scaled(&mut self, dx: f64, dy: f64, sensitivity: f64, invert: bool, turn_scale: f64) {
        if self.lock > 0.0 {
            return;
        }
        let rate = self.max_turn / LOOK_SCALE;
        self.aim_yaw -= dx * sensitivity * rate * turn_scale;
        let [low, high] = self.pitch_range();
        self.aim_pitch = clamp(self.aim_pitch + (if invert { dy } else { -dy }) * sensitivity * rate, low, high);
    }

    /// spawn(x, y, z, yaw): fresh, on the ground near `(x, y, z)` clear of world geometry.
    pub fn spawn(&mut self, x: f64, y: f64, z: f64, yaw: f64, world: &mut dyn UnitsWorld) {
        self.spawn_clear_with(
            world,
            x,
            y,
            z,
            yaw,
            |w, origin, direction, far| w.cast(origin, direction, far),
            |w, center, radius| w.overlaps_sphere(center, radius),
        );
    }

    // Cold page births use the same reset with the native collision owner.
    // A supplied query also keeps synthetic fixtures independent of a world.
    pub fn spawn_with(&mut self, x: f64, y: f64, z: f64, yaw: f64,
        mut cast: impl FnMut(&Vector3, &Vector3, f64) -> Option<super::world::CastHit>) {
        self.spawn_clear_with(
            &mut cast,
            x,
            y,
            z,
            yaw,
            |c, origin, direction, far| c(origin, direction, far),
            |_, _, _| false,
        );
    }

    pub(crate) fn spawn_clear_with<C: ?Sized>(
        &mut self,
        ctx: &mut C,
        x: f64,
        y: f64,
        z: f64,
        yaw: f64,
        cast: impl FnMut(&mut C, &Vector3, &Vector3, f64) -> Option<super::world::CastHit>,
        overlaps: impl FnMut(&mut C, [f64; 3], f64) -> bool,
    ) {
        self.pass_through = None;
        let (pos, grounded) = resolve_clear_spawn_with(ctx, x, y, z, yaw, 0.50, 0.15, cast, overlaps);
        self.position = pos;
        self.velocity = [0.0; 3];
        self.normal = [0.0, 1.0, 0.0];
        self.aim_yaw = yaw;
        self.aim_pitch = -0.07;
        self.posture = Posture::Stand;
        self.air = None;
        self.dive = 0.0;
        self.state_time = 0.0;
        self.lock = 0.0;
        self.fuel = if self.jet.recharge > 0.0 { 0.5 } else { 0.0 };
        self.grounded = grounded;
        self.ground_adjustment = 0.0;
        self.previous = self.position;
        self.settled = self.position;
    }
}

impl Droideka {
    /// look(dx, dy, sensitivity, invert): its tick turns
    /// and pitches by what the mouse gave.
    pub fn look(&mut self, dx: f64, dy: f64, sensitivity: f64, invert: bool) {
        self.look_x += dx * sensitivity;
        self.look_y += (if invert { dy } else { -dy }) * sensitivity;
    }

    pub fn pitch_range(&self) -> [f64; 2] {
        self.pitch_limits
    }

    /// eye(feet, out): EyePointOffset over its origin (1 m rolled).
    pub fn eye(&self, feet: &Vector3) -> Vector3 {
        Vector3 { x: feet.x, y: feet.y + if self.rolled() { 1.0 } else { self.eye_height }, z: feet.z }
    }

    /// toggleShield(): each press of the secondary trigger raises or lowers
    /// it (not while rolled or dead, and only with some left to raise).
    pub fn toggle_shield(&mut self) {
        let rolled = self.rolled();
        let dead = self.dead;
        let Some(shield) = &mut self.shield else { return };
        if rolled || dead {
            return;
        }
        shield.on = !shield.on && shield.value > 0.0;
    }

    /// absorb(amount, onShield): the shield takes the
    /// damage first, by the attack's ShieldScale; returns what is left for
    /// health. `hit(body, taken)` is onShieldHit, called where the
    /// JavaScript calls it (after the shield took its part, before it drops).
    pub fn absorb(&mut self, amount: f64, on_shield: f64, mut hit: impl FnMut(&Droideka, f64)) -> f64 {
        match &self.shield {
            Some(shield) if shield.on && on_shield > 0.0 => {}
            _ => return amount,
        }
        let shield = self.shield.as_mut().unwrap();
        let taken = v8math::min(shield.value, on_shield);
        shield.value -= taken;
        if taken > 0.0 {
            hit(self, taken);
        }
        let shield = self.shield.as_mut().unwrap();
        if shield.value <= 0.0 {
            shield.on = false;
        }
        amount * (1.0 - taken / on_shield)
    }

    /// nextGun(out): the next gun's muzzle, in turn (its
    /// barrels alternating), off the hidden gun rig.
    pub fn next_gun(&mut self, rig: &mut DroidekaRig) -> Option<Vector3> {
        let guns = rig.barrels.len() as f64;
        if guns == 0.0 {
            return None;
        }
        let index = self.gun % guns;
        let barrels = rig.barrels.get(index as usize).map_or(0, |b| b.len()) as f64;
        let barrel = (self.gun / guns).floor() % if barrels > 0.0 { barrels } else { 1.0 };
        self.last_gun = Some(LastGun { index, barrel });
        self.gun = (self.gun + 1.0) % (guns * 2.0);
        self.gun_at(rig, self.last_gun.clone())
    }

    /// gunAt(out, selected): a barrel's place in the world.
    pub fn gun_at(&self, rig: &mut DroidekaRig, selected: Option<LastGun>) -> Option<Vector3> {
        let s = selected?;
        if s.index < 0.0 || s.barrel < 0.0 || s.index.fract() != 0.0 || s.barrel.fract() != 0.0 {
            return None;
        }
        rig.gun_at(s.index as usize, s.barrel as usize)
    }

    /// spawn(x, y, z, yaw) up to its mode: on the ground
    /// near the point clear of world geometry, still, its shield full and down.
    /// The caller enters mode 0 and resets the rig's animator.
    pub fn spawn_place(&mut self, x: f64, y: f64, z: f64, yaw: f64, world: &mut dyn UnitsWorld) {
        self.spawn_clear_with(
            world,
            x,
            y,
            z,
            yaw,
            |w, p, d, far| w.cast(p, d, far),
            |w, c, r| w.overlaps_sphere(c, r),
        );
    }
    /// Droideka.spawn uses this same reset beside the client collision owner.
    /// The query is native; only its resource mirrors return to the host.
    pub fn spawn_with(&mut self,x:f64,y:f64,z:f64,yaw:f64,
        mut cast:impl FnMut(&Vector3,&Vector3,f64)->Option<super::world::CastHit>) {
        self.spawn_clear_with(
            &mut cast,
            x,
            y,
            z,
            yaw,
            |c, p, d, far| c(p, d, far),
            |_, _, _| false,
        );
    }
    pub(crate) fn spawn_clear_with<C: ?Sized>(
        &mut self,
        ctx: &mut C,
        x: f64,
        y: f64,
        z: f64,
        yaw: f64,
        cast: impl FnMut(&mut C, &Vector3, &Vector3, f64) -> Option<super::world::CastHit>,
        overlaps: impl FnMut(&mut C, [f64; 3], f64) -> bool,
    ) {
        let (pos, _) = resolve_clear_spawn_with(ctx, x, y, z, yaw, 0.60, 0.0, cast, overlaps);
        self.position = pos;
        self.velocity = [0.0; 3];
        self.aim_yaw = yaw;
        self.aim_pitch = 0.0;
        self.legs = 0.0;
        self.spin = 0.0;
        self.dead = false;
        // Its guns start each life on their line in the clip.
        self.gun_yaw = [0.0; 2];
        self.gun_pitch = [0.0; 2];
        // Each life's shield starts full and down.
        if let Some(shield) = &mut self.shield {
            shield.on = false;
            shield.value = shield.max;
        }
    }
}

#[allow(unused_imports)]
use {arr as _arr, v3 as _v3};
