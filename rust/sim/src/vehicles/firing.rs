//! The geometry read by vehicles.js's firing methods. The hull keeps its
//! existing pose and rig; prepared keys identify the same fire nodes and
//! aimer limits without constructing a second skeleton.
use super::hull::{truthy, Hull, UP};
use super::pose::aim_vector;
use three::{NodeId, Vector3};

/// Keys resolved from a weapon's prepared class and its existing rig.
#[derive(Clone, Debug, Default)]
pub struct WeaponGeometry {
    /// Weapon FirePointName, used when a nonempty muzzle array is indexed
    /// by a value that is not one of its array indices.
    pub weapon_node: Option<NodeId>,
    /// First aimer's FirePointName || node || weapon FirePointName, or
    /// just the weapon FirePointName when there is no first aimer.
    pub fallback_node: Option<NodeId>,
    /// Each aimer's FirePointName node, falling back to its bone.
    pub direction_nodes: Vec<Option<NodeId>>,
    /// num(aimer.FireOutsideLimits ?? seat.settings.FireOutsideLimits, 0).
    pub outside_limits: Vec<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Muzzle {
    pub node: Option<NodeId>,
    pub aimer: Option<usize>,
    /// A muzzle's emitter, or the weapon's emitter when None.
    pub emitter: Option<usize>,
}

/// JavaScript's array lookup after `barrel++ % length`. An invalid or
/// fractional index leaves the selected muzzle undefined but still steps
/// the numeric barrel field.
pub fn next_barrel(barrel: &mut f64, length: usize) -> Option<usize> {
    if length == 0 {
        return None;
    }
    let index = *barrel % length as f64;
    *barrel += 1.0;
    (index >= 0.0 && index < length as f64 && index.fract() == 0.0).then_some(index as usize)
}

impl Hull {
    pub(crate) fn human_gunner_sight(&self, seat: usize) -> bool {
        (!self.flying || seat != 0)
            && self.seats[seat].lease.is_some_and(|lease| lease.human || lease.network_human)
    }

    pub fn fire_nose(&self) -> Vector3 {
        let mut out = Vector3::new(
            self.center.x,
            self.center.y + 0.5,
            self.center.z + self.size.z * 0.5,
        );
        out.apply_matrix4(&self.matrix);
        out
    }

    pub fn reticle_ray(&self, seat: usize, from: &Vector3) -> Vector3 {
        if let Some(target) = self.pose.as_ref().expect("a firing rig").seats[seat].target {
            let mut out = Vector3::default();
            out.sub_vectors(&target, from);
            if out.length_sq() > 1e-6 {
                out.normalize();
                return out;
            }
        }
        self.seat_forward(seat)
    }

    pub fn bot_aim(&self, seat: usize) -> Vector3 {
        let pose = &self.pose.as_ref().expect("a firing rig").seats[seat];
        if self.seats[seat].lease.is_some() && pose.aiming {
            pose.aim
        } else {
            self.seat_forward(seat)
        }
    }

    /// Step the barrel before the clock callback, then write that barrel's
    /// kick time and read the fire point from the current retained rig.
    /// A world publishes/reloads the hull around clock when its callback
    /// can inspect or change it. The prepared rig's object layout is fixed.
    pub fn muzzle_of(
        &mut self,
        seat: usize,
        weapon: usize,
        keys: &WeaponGeometry,
        mut clock: impl FnMut(&mut Hull) -> f64,
        out: &mut Vector3,
    ) -> Muzzle {
        let (selected, count) = {
            let p = self.pose.as_mut().expect("a firing rig");
            let w = &mut p.seats[seat].weapons[weapon];
            (next_barrel(&mut w.barrel, w.muzzles.len()), w.muzzles.len())
        };
        let barrel = selected.and_then(|k| {
            self.pose.as_ref().unwrap().seats[seat].weapons[weapon].muzzles[k].barrel
        });
        if barrel.is_some() {
            let now = clock(self);
            self.pose.as_mut().unwrap().seats[seat].weapons[weapon].muzzles[selected.unwrap()]
                .kick_at = Some(now);
        }
        let p = self.pose.as_mut().unwrap();
        let rig = &p.rig.seats[seat].weapons[weapon];
        let node = selected
            .map(|k| rig.muzzles[k].fire_node)
            .or(if count == 0 {
                keys.fallback_node
            } else {
                keys.weapon_node
            });
        let aimer = if count > 0 {
            selected.and_then(|k| rig.muzzles[k].source_aimer)
        } else {
            p.seats[seat].weapons[weapon]
                .aimers
                .first()
                .and_then(|a| a.bone.map(|_| 0))
        };
        if let Some(node) = node {
            p.rig.tree.get_world_position(node, out);
        } else {
            *out = self.fire_nose();
        }
        Muzzle {
            node,
            aimer,
            emitter: selected,
        }
    }

    pub fn muzzle_of_seat(
        &mut self,
        seat: usize,
        weapon: usize,
        keys: &WeaponGeometry,
        clock: impl FnMut(&mut Hull) -> f64,
        out: &mut Vector3,
    ) -> Muzzle {
        let mut result = self.muzzle_of(seat, weapon, keys, clock, out);
        let p = self.pose.as_mut().unwrap();
        if result.node.is_none() {
            if let Some(node) = p.seats[seat].turret {
                result.node = Some(node);
                p.rig.tree.get_world_position(node, out);
            }
        }
        result
    }

    pub fn held_by_limits(
        &self,
        seat: usize,
        weapon: usize,
        aimer: Option<usize>,
        keys: &WeaponGeometry,
    ) -> bool {
        let Some(index) = aimer else { return false };
        let a = &self.pose.as_ref().unwrap().seats[seat].weapons[weapon].aimers[index];
        a.bone.is_some() && a.in_limits == Some(false) && keys.outside_limits[index] == 0.0
    }

    pub fn shot_direction(
        &self,
        seat: usize,
        weapon: usize,
        aimer: Option<usize>,
        keys: &WeaponGeometry,
        from: &Vector3,
        target: Option<&Vector3>,
        fallback: Option<&Vector3>,
    ) -> Vector3 {
        let p = self.pose.as_ref().expect("a firing rig");
        if let Some(a) = aimer
            .map(|k| &p.seats[seat].weapons[weapon].aimers[k])
            .filter(|a| a.bone.is_some())
        {
            if let Some(target) = target {
                let Some(direction) = converged_direction(from, target) else { return a.facing; };
                let along = direction.dot(&a.facing);
                let aligned = if self.human_gunner_sight(seat) {
                    along >= v8math::cos(std::f64::consts::PI / 180.0)
                } else {
                    a.on_target && along > 0.0
                };
                if aligned || self.split_gun_converges(seat, a, from, target) {
                    return direction;
                }
            }
            if !a.posed {
                return a.facing;
            }
            let node = keys.direction_nodes[aimer.unwrap()].or(a.bone).unwrap();
            let mut out = Vector3::new(0.0, 0.0, 1.0);
            out.transform_direction(&p.rig.tree.node(node).matrix_world);
            return out;
        }
        if self.human_gunner_sight(seat) {
            let forward = self.player_seat_forward(seat);
            return match target {
                Some(target) => mount_direction(from, target, forward),
                None => fallback.copied().unwrap_or(forward),
            };
        }
        if let Some(fallback) = fallback { return *fallback; }
        if let Some(target) = target {
            let mut out = Vector3::default();
            out.sub_vectors(target, from).normalize();
            return out;
        }
        let view = &self.seats[self.seat_index];
        aim_vector(view.aim_yaw, view.pitch)
    }

    pub fn beam_direction(
        &mut self,
        seat: usize,
        weapon: usize,
        node: Option<NodeId>,
        aimer: Option<usize>,
        keys: &WeaponGeometry,
        beam_from: &mut Vector3,
    ) -> Vector3 {
        let from = if let Some(node) = node {
            self.pose
                .as_mut()
                .expect("a firing rig")
                .rig
                .tree
                .get_world_position(node, beam_from)
        } else {
            *beam_from = self.fire_nose();
            *beam_from
        };
        let target = self.pose.as_ref().unwrap().seats[seat].target;
        let fallback = self.crewed(seat).then(|| self.bot_aim(seat));
        self.shot_direction(
            seat,
            weapon,
            aimer,
            keys,
            &from,
            target.as_ref(),
            fallback.as_ref(),
        )
    }
}

/// Unit direction from a weapon's muzzle to its convergence point.
pub fn converged_direction(muzzle: &Vector3, target: &Vector3) -> Option<Vector3> {
    let mut direction = *target;
    direction.sub(muzzle);
    (direction.length_sq() > 1e-8).then(|| *direction.normalize())
}

/// Use the standard seat arc when the weapon has no separate aimer node.
pub fn mount_direction(muzzle: &Vector3, target: &Vector3, forward: Vector3) -> Vector3 {
    let Some(direction) = converged_direction(muzzle, target) else { return forward };
    let along = direction.dot(&forward);
    // A close target under a chase camera can be behind the muzzle.
    if along <= 0.0 {
        return forward;
    }
    let mut right = Vector3::default();
    right.cross_vectors(&UP, &forward);
    if right.length_sq() < 1e-8 {
        return forward;
    }
    right.normalize();
    let mut up = Vector3::default();
    up.cross_vectors(&forward, &right);
    let yaw = v8math::atan2(direction.dot(&right), along)
        .clamp(-std::f64::consts::FRAC_PI_6, std::f64::consts::FRAC_PI_6);
    let pitch = v8math::asin(direction.dot(&up).clamp(-1.0, 1.0))
        .clamp(-std::f64::consts::FRAC_PI_4, std::f64::consts::FRAC_PI_4);
    let horizontal = v8math::cos(pitch);
    let mut limited = forward;
    limited.multiply_scalar(v8math::cos(yaw) * horizontal);
    limited.add_scaled_vector(&right, v8math::sin(yaw) * horizontal);
    limited.add_scaled_vector(&up, v8math::sin(pitch));
    limited
}

/// The normal scratch vector is written only for a truthy pitch.
pub fn spread(yaw: f64, pitch: f64, direction: &mut Vector3, normal: &mut Vector3) {
    if truthy(yaw) {
        direction.apply_axis_angle(&UP, yaw);
    }
    if truthy(pitch) {
        normal.cross_vectors(direction, &UP).normalize();
        direction.apply_axis_angle(normal, pitch);
    }
}

pub fn tow_held(tow_cable: bool, target: f64) -> bool {
    tow_cable && target >= 0.0
}

/// The lower arc to the sight point. No correction when the shell would
/// expire en route or can't reach the target at its authored muzzle speed.
pub(super) fn shell_direction(delta: Vector3, speed: f64, gravity: f64, life: f64) -> Option<Vector3> {
    let horizontal = delta.x.hypot(delta.z);
    if !(horizontal > 1e-6 && speed > 0.0 && gravity > 0.0) {
        return None;
    }
    let speed_sq = speed * speed;
    let discriminant = speed_sq * speed_sq - gravity * (gravity * horizontal * horizontal + 2.0 * delta.y * speed_sq);
    if discriminant < 0.0 { return None; }
    let rise = (gravity * horizontal * horizontal + 2.0 * delta.y * speed_sq)
        / (speed_sq + discriminant.sqrt());
    let length = horizontal.hypot(rise);
    (length / speed <= life).then(|| Vector3::new(delta.x / length, rise / length, delta.z / length))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_elevated_muzzle_fires_down_toward_the_sight_point() {
        let muzzle = Vector3::new(1.5, 3., 2.);
        let target = Vector3::new(0., 0., 20.);
        let aim = mount_direction(&muzzle, &target, Vector3::new(0., 0., 1.));
        let mut impact = muzzle;
        impact.add_scaled_vector(&aim, (target.z - muzzle.z) / aim.z);
        assert!(impact.distance_to(&target) < 1e-9);
        assert!(converged_direction(&muzzle, &muzzle).is_none());
    }

    #[test]
    fn the_default_mount_stays_in_its_arc_and_never_fires_backwards() {
        let muzzle = Vector3::new(1., 2., 3.);
        let forward = Vector3::new(0., 0., 1.);
        assert_eq!(mount_direction(&muzzle, &Vector3::new(1., 2., 2.), forward), forward);
        let side = mount_direction(&muzzle, &Vector3::new(60., 2., 4.), forward);
        assert!((side.x - 0.5).abs() < 1e-9);
        assert!((side.length() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn shell_lifts_above_a_level_target_and_respects_lifetime() {
        let delta = Vector3::new(0., 0., 70.);
        let aim = shell_direction(delta, 50., 9.8, 3.).unwrap();
        let time = delta.z / (aim.z * 50.);
        assert!(aim.y > 0.);
        assert!((aim.y * 50. * time - 4.9 * time * time).abs() < 1e-9);
        assert!(shell_direction(delta, 50., 9.8, 1.).is_none());
    }
}
