//! Predict the first impact of the local BF1 aircraft's primary weapon.
use super::{Hulls, Receiver, k, n};
use crate::online::{hud::{Aim, AimHorizontal}, shot_aim};
use bfe_content::{defs::VehicleClassDef, odf::num, value::Value};
use bfe_sim::{
    collision::Ray,
    units::shapes::segment_shape,
    vehicles::{
        firing::{converged_direction, mount_direction},
        pose::{AIM_REACH, AIMED, aimer_turn},
    },
};
use serde_json::Value as Record;
use three::{Matrix4, Quaternion, Vector3};

pub(super) struct Weapon {
    trajectory: Trajectory,
    muzzles: Vec<Muzzle>,
    eye: Vector3,
    beam_emitter: Option<BeamEmitter>,
}

struct BeamEmitter {
    node: Option<usize>,
}

struct Muzzle {
    origin: Option<usize>,
    aimer: Option<Aimer>,
}

#[derive(Clone, Copy)]
struct Aimer {
    bone: usize,
    parent: usize,
    direction: usize,
    rest: Quaternion,
    yaw: [f64; 2],
    pitch: [f64; 2],
    wrap_yaw: bool,
    fire_outside: bool,
    turret: bool,
    owner: Option<u32>,
    muzzle_moves: bool,
    direction_moves: bool,
}

impl Aimer {
    /// Restore the bind orientation and aim at the same finite sight point as
    /// the simulation. The presentation rig's current angle comes from seat
    /// yaw/pitch alone, so its barrel can still be pointed below the shot.
    fn shot(
        self,
        nodes: &[f64],
        mut origin: Vector3,
        target: Vector3,
        gunner: bool,
        occupied: u16,
    ) -> Option<(Vector3, Vector3)> {
        let bone = matrix(nodes, self.bone)?;
        let mut fire = matrix(nodes, self.direction)?;
        let mut posed_bone = bone;
        let mut pivot = position(&bone);
        let owned = self.owner.is_some_and(|seat| occupied.checked_shr(seat).unwrap_or(0) & 1 != 0);
        if !self.turret {
            let parent = matrix(nodes, self.parent)?;
            let mut inverse_parent = parent;
            inverse_parent.invert();
            pivot.apply_matrix4(&inverse_parent);
            let mut inverse_bone = bone;
            inverse_bone.invert();
            let mut wanted = target;
            if gunner && self.muzzle_moves {
                let mut offset = origin;
                offset.apply_matrix4(&inverse_bone);
                offset.z = 0.;
                offset.apply_matrix4(&bone).sub(&position(&bone));
                wanted.sub(&offset);
            }
            let mut inverse_rest = self.rest;
            inverse_rest.invert();
            wanted.apply_matrix4(&inverse_parent).sub(&pivot).apply_quaternion(&inverse_rest);
            let mut yaw = wanted.x.atan2(wanted.z);
            if self.wrap_yaw && yaw < 0. {
                yaw += std::f64::consts::TAU;
            }
            let pitch = wanted.y.atan2(wanted.x.hypot(wanted.z));
            let in_arc = |angle: f64, [lo, hi]: [f64; 2]| lo == hi || (lo..=hi).contains(&angle);
            if !self.fire_outside && !(in_arc(yaw, self.yaw) && in_arc(pitch, self.pitch)) {
                return None;
            }
            let turn = aimer_turn(
                self.rest,
                yaw.max(self.yaw[0]).min(self.yaw[1]),
                pitch.max(self.pitch[0]).min(self.pitch[1]),
            );
            let mut local = Matrix4::default();
            local.multiply_matrices(&inverse_parent, &bone);
            let mut scale = Vector3::default();
            local.decompose(&mut Vector3::default(), &mut Quaternion::default(), &mut scale);
            posed_bone.compose(&pivot, &turn, &scale);
            posed_bone.premultiply(&parent);
            pivot = position(&posed_bone);
            if !owned {
                let mut delta = Matrix4::default();
                delta.multiply_matrices(&posed_bone, &inverse_bone);
                if self.muzzle_moves {
                    origin.apply_matrix4(&delta);
                }
                if self.direction_moves {
                    fire.premultiply(&delta);
                }
            }
        }
        let mut facing = Vector3::new(0., 0., 1.);
        facing.transform_direction(&fire);
        let mut bone_facing = Vector3::new(0., 0., 1.);
        bone_facing.transform_direction(&posed_bone);
        if owned {
            facing = bone_facing;
        }
        let direction = converged_direction(&origin, &target).filter(|direction| {
            let along = direction.dot(&bone_facing);
            if gunner {
                along >= AIMED.cos()
            } else {
                along > 0. && converged_direction(&pivot, &target)
                    .is_some_and(|bearing| bearing.dot(&bone_facing) > AIMED.cos())
            }
        }).unwrap_or(facing);
        Some((origin, direction))
    }
}

#[derive(Clone, Copy)]
struct Trajectory {
    speed: f64,
    life: f64,
    gravity: f64,
    beam: bool,
}

impl Trajectory {
    fn new(ordnance: &Value, flight: bfe_sim::flight::Tuning) -> Option<Self> {
        let number = |key, fallback| num(ordnance.get(key), fallback);
        // Match the BF1 launch parameters in the simulation's ordnance owner.
        let base = ordnance.get("base").and_then(Value::as_str)?;
        let (speed, life, gravity) = match base {
            "beam" => (600., 1., 0.),
            "bullet" => (number("Velocity", 150.), number("LifeSpan", 2.), 0.),
            "shell" => (number("Velocity", 35.), number("LifeSpan", 3.), -9.8 * number("Gravity", 1.)),
            "missile" => (flight.missile_speed, flight.missile_lifetime, 0.),
            "fatray" => (number("Velocity", 100.), number("LifeSpan", 0.45), 0.),
            "towcable" | "grenade" | "sticky" => return None,
            _ => (number("Velocity", 0.), number("LifeSpan", 0.), 0.),
        };
        (speed.is_finite() && speed > 0. && life.is_finite() && life > 0. && gravity.is_finite())
            .then_some(Self { speed, life, gravity, beam: base == "beam" })
    }

    fn trace(
        self,
        mut from: Vector3,
        mut velocity: Vector3,
        mut cast: impl FnMut(Vector3, Vector3, f64) -> Option<f64>,
    ) -> (Vector3, Option<f64>) {
        velocity.multiply_scalar(self.speed);
        // Bound the number of sweeps for modded shells with very long lifetimes.
        let mut life = if self.gravity == 0. { self.life } else { self.life.min(20.) };
        let mut travelled = 0.;
        let tick = 1. / 60.;
        while life > 0. {
            // Straight rounds can use one cast. Shells use the simulation's
            // gravity-before-motion order, with one sweep per four ticks.
            let mut to = from;
            if self.gravity == 0. {
                to.add_scaled_vector(&velocity, life);
                life = 0.;
            } else {
                for _ in 0..4 {
                    let step = life.min(tick);
                    velocity.y += self.gravity * tick;
                    to.add_scaled_vector(&velocity, step);
                    life -= step;
                    if life <= 0. {
                        break;
                    }
                }
            }
            let mut direction = to;
            direction.sub(&from);
            let distance = direction.length();
            if distance.is_finite() && distance > 1e-6 {
                direction.multiply_scalar(1. / distance);
                if let Some(hit) = cast(from, direction, distance) {
                    from.add_scaled_vector(&direction, hit);
                    return (from, Some(travelled + hit));
                }
                travelled += distance;
            }
            from = to;
        }
        (from, None)
    }
}

fn node_index(value: &Record) -> Option<usize> {
    usize::try_from(value.as_u64()?).ok()
}

pub(super) fn weapons(name: &str, class: &VehicleClassDef, records: &Record, nodes: &[Record]) -> Vec<Option<Weapon>> {
    let flight = bfe_sim::flight::Tuning::of(bfe_sim::flight::config::flight_class(name));
    let parent = |node: usize| node_index(&nodes[node]["parent"]);
    let belongs_to = |mut node: usize, bone: usize| {
        while node != bone {
            let Some(next) = parent(node) else { return false };
            node = next;
        }
        true
    };
    let named = |name: Option<&Value>| {
        let name = name.and_then(Value::as_str)?;
        nodes.iter().position(|node| node["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)))
    };
    class.seats.iter().enumerate().map(|(seat, definition)| {
        let seat_record = &records["seats"][seat];
        let (_, index, weapon, def, trajectory) = definition.weapons.iter().enumerate().filter_map(|(index, weapon)| {
            let def = weapon.get("def")?;
            let trajectory = Trajectory::new(def.get("ordnance")?, flight)?;
            let channel = num(def.get("channel"), index as f64);
            Some((channel, index, weapon, def, trajectory))
        }).min_by_key(|candidate| candidate.0 != 0.)?;
        let rig = &seat_record["weapons"][index];
        let turret = node_index(&seat_record["view"]["turret"]);
        let aimers = weapon.get("aimers").and_then(Value::as_array).unwrap_or(&[]);
        let aimer = |index: usize, muzzle: Option<usize>| {
            let rig_aimer = &rig["aimers"][index];
            let authored = aimers.get(index)?;
            let bone = node_index(&rig_aimer["bone"])?;
            let pose = &nodes[bone]["pose"];
            let direction = named(authored.get("FirePointName")).unwrap_or(bone);
            let limits = |key: &str| std::array::from_fn(|i| rig_aimer[key][i].as_f64().unwrap_or(0.));
            Some(Aimer {
                bone,
                parent: parent(bone)?,
                direction,
                rest: Quaternion::new(pose[3].as_f64()?, pose[4].as_f64()?, pose[5].as_f64()?, pose[6].as_f64()?),
                yaw: limits("yawLimits"),
                pitch: limits("pitchLimits"),
                wrap_yaw: rig_aimer["wrapYaw"].as_bool().unwrap_or(false),
                fire_outside: num(authored.get("FireOutsideLimits").filter(|v| !v.is_null())
                    .or_else(|| definition.record.get("settings").and_then(|settings| settings.get("FireOutsideLimits"))), 0.) != 0.,
                turret: Some(bone) == turret,
                owner: node_index(&rig_aimer["owner"]).and_then(|i| u32::try_from(i).ok()),
                muzzle_moves: muzzle.is_some_and(|node| belongs_to(node, bone)),
                direction_moves: belongs_to(direction, bone),
            })
        };
        let mut muzzles: Vec<_> = rig["muzzles"].as_array().into_iter().flatten().filter_map(|entry| {
            let origin = Some(node_index(&entry["fireNode"])?);
            Some(Muzzle {
                origin,
                aimer: node_index(&entry["sourceAimer"]).and_then(|index| aimer(index, origin)),
            })
        }).collect();
        let beam_emitter = (trajectory.beam && muzzles.is_empty())
            .then(|| BeamEmitter { node: node_index(&rig["fire"]) });
        if muzzles.is_empty() {
            let first = aimers.first();
            let origin = named(first.and_then(|a| a.get("FirePointName")))
                .or_else(|| named(first.and_then(|a| a.get("node"))))
                .or_else(|| named(def.get("FirePointName")))
                .or(turret);
            muzzles.push(Muzzle { origin, aimer: aimer(0, origin) });
        }
        let eye = &seat_record["view"]["eye"];
        let component = |i: usize| eye[i].as_f64().unwrap_or(0.);
        Some(Weapon {
            trajectory, muzzles, beam_emitter,
            eye: Vector3::new(component(0), component(1), component(2)),
        })
    }).collect()
}

fn matrix(nodes: &[f64], node: usize) -> Option<Matrix4> {
    let offset = node * n::STRIDE + n::WORLD;
    Some(Matrix4 { elements: nodes.get(offset..offset + 16)?.try_into().ok()? })
}

fn position(world: &Matrix4) -> Vector3 {
    Vector3::new(world.elements[12], world.elements[13], world.elements[14])
}

impl Hulls {
    pub(crate) fn aircraft_impact(
        &self,
        receiver: &Receiver,
        (sight_origin, direction): ([f64; 3], [f64; 3]),
        ignored: Option<u32>,
        aimed: &shot_aim::Scene,
    ) -> Option<Aim> {
        if !receiver.own.alive || receiver.own.mount_kind != k::VEHICLE {
            return None;
        }
        let (id, generation, seat) = receiver.own.mount?;
        let slot = &self.slots[*self.bound.get(&(id, generation))?];
        let model = &self.models[slot.model];
        let weapon = model.classic_aircraft_weapons.get(seat)?.as_ref()?;
        let nodes = self.owner.slot_nodes(slot.rig, 0)?;
        let root = matrix(nodes, 0)?;
        let horizontal_origin = if seat == 0 {
            [root.elements[12], root.elements[13], root.elements[14]]
        } else {
            sight_origin
        };
        let mut forward = Vector3::new(direction[0], direction[1], direction[2]);
        forward.normalize();
        let mut collision = self.collision.borrow_mut();
        let mut cast = |from: Vector3, along: Vector3, distance: f64, include_water: bool| {
            let ray = Ray { ox: from.x, oy: from.y, oz: from.z, dx: along.x, dy: along.y, dz: along.z };
            let solid = collision.ray_hit_masked(
                self.world, ray, distance, ignored.map_or(-1, |body| body as i32),
                bfe_content::collision::mask::ORDNANCE,
            ).map(|(_, hit)| hit.distance);
            let water = self.water.as_ref().filter(|_| include_water).and_then(|water| {
                let mut to = from;
                to.add_scaled_vector(&along, distance);
                water.crossing(&from, &to).map(|point| from.distance_to(&point))
            });
            let mut nearest = [solid, water].into_iter().flatten().reduce(f64::min);
            for (id, shape) in &aimed.targets {
                if *id != receiver.own.id as u32 {
                    if let Some(hit) = segment_shape(&from, &along, nearest.unwrap_or(distance), shape) {
                        nearest = Some(hit);
                    }
                }
            }
            nearest
        };
        // A flight pilot's guns converge from the seat eye along the nose.
        // The other seats converge from their own first-person or chase sight.
        let mut eye = if seat == 0 {
            let mut eye = weapon.eye;
            *eye.apply_matrix4(&root)
        } else {
            Vector3::new(sight_origin[0], sight_origin[1], sight_origin[2])
        };
        let reach = cast(eye, forward, AIM_REACH, false).unwrap_or(AIM_REACH);
        let target = *eye.add_scaled_vector(&forward, reach);

        let occupied = receiver.vehicle_seats(id, generation);
        let b = model.bounds;
        let mut nose = Vector3::new((b[0] + b[3]) * 0.5, (b[1] + b[4]) * 0.5 + 0.5, b[5]);
        nose.apply_matrix4(&root);
        let mut count = 0;
        let mut first_hit = None;
        let mut expiry = Vector3::default();
        for muzzle in &weapon.muzzles {
            let origin = muzzle.origin.and_then(|node| matrix(nodes, node))
                .map_or(nose, |world| position(&world));
            let (origin, mut direction) = if let Some(aimer) = muzzle.aimer {
                let Some(shot) = aimer.shot(nodes, origin, target, seat != 0, occupied) else { continue };
                shot
            } else if seat != 0 {
                (origin, mount_direction(&origin, &target, forward))
            } else {
                (origin, forward)
            };
            // Without a barrel emitter, a persistent beam still starts at
            // the muzzle, but the simulation re-aims it from the weapon or
            // seat emitter. The LAAT/i wing laser takes this path.
            if let Some(emitter) = &weapon.beam_emitter {
                direction = if seat != 0 {
                    let reference = emitter.node.and_then(|node| matrix(nodes, node))
                        .map_or(nose, |world| position(&world));
                    mount_direction(&reference, &target, forward)
                } else {
                    forward
                };
            }
            let (point, hit) = weapon.trajectory.trace(origin, direction, |from, along, distance| {
                cast(from, along, distance, !weapon.trajectory.beam)
            });
            count += 1;
            // Use a real impact when barrels straddle an obstruction. In
            // empty sky use the middle of their endpoints to avoid flicker.
            if let Some(distance) = hit.filter(|d| first_hit.is_none_or(|(_, nearest)| *d < nearest)) {
                first_hit = Some((point, distance));
            }
            expiry.add(&point);
        }
        if count == 0 {
            return None;
        }
        let point = first_hit.map_or_else(|| *expiry.multiply_scalar(1. / f64::from(count)), |(point, _)| point);
        // Keep the lateral anchor independent of impact distance and barrel
        // selection. The same distant centerline is projected in either view.
        let sight = std::array::from_fn(|axis| horizontal_origin[axis] + 1024. * direction[axis]);
        Some(Aim { point: [point.x, point.y, point.z], horizontal: AimHorizontal::Sight(sight) })
    }
}
