import { FLIGHT_CLASSES } from './config.js';
import * as THREE from 'three';
import { unitsArray } from '../hud-units.js';
const f=new THREE.Vector3(),d=new THREE.Vector3(),point=new THREE.Vector3();
const hit={point:new THREE.Vector3(),normal:new THREE.Vector3()};
const mLos=new THREE.Vector3(),mVelNorm=new THREE.Vector3(),mLosNorm=new THREE.Vector3(),mRel=new THREE.Vector3(),mOmega=new THREE.Vector3(),mAccel=new THREE.Vector3(),mWanted=new THREE.Vector3();
const mQ=new THREE.Quaternion(),mQTarget=new THREE.Quaternion(),mQIdentity=new THREE.Quaternion();
const ZERO_VEC=new THREE.Vector3();

function eligible(v,t,minDot,best=-Infinity) {
  if(!t?.alive || t===v.aiTarget || t.vehicle===v)return false;
  const units=v.system.units;
  const relation=units?.relation?.(v.team,t.team) ?? (t.team===v.team?1:-1);
  if(relation>=0)return false;
  const lockRange=v.flightConfig.lockRange;
  const tp=t.position;
  if(tp){
    const vp=v.position;
    const dx=tp.x-vp.x,dy=tp.y-vp.y,dz=tp.z-vp.z;
    const margin=t.building?48:t.vehicle?24:8;
    const maxR=lockRange+margin;
    if(dx*dx+dy*dy+dz*dz>maxR*maxR)return false;
  }
  if(t.aimPoint)t.aimPoint(point);else point.copy(tp);
  d.subVectors(point,v.position);
  const distSq=d.lengthSq();
  if(distSq>lockRange*lockRange||distSq<1)return false;
  const distance=Math.sqrt(distSq);
  const dot=d.divideScalar(distance).dot(f);
  if(dot<minDot || dot<=best)return false;
  const contact=v.system.collision.cast(v.position,d,distance,hit,v.body);
  if(contact && !(t.vehicle && contact.body?.owner===t.vehicle) && contact.distance<distance-2)return false;
  return dot;
}
function acquire(v,cone) {
  const minDot=Math.cos(cone*Math.PI/180);
  let best=-Infinity, target=null;
  const units=unitsArray(v.system.units);
  for(let i=0;i<units.length;i++){
    const unit=units[i];
    const score=eligible(v,unit,minDot,best);
    if(score!==false){best=score;target=unit;}
  }
  return target;
}
export function updateFlightTarget(v,dt,press=false) {
  const c=v.flightConfig;if(!c)return;
  if(!v.occupied){
    v.flightAssistId=-1;
    v.flightLockId=-1;
    v.flightLockTimer=0;
    v.flightLostLOS=0;
    v.flightLockState='';
    const seats=v.seats;
    if(seats){
      for(let i=0;i<seats.length;i++){
        const ws=seats[i].weapons;
        for(let j=0;j<ws.length;j++){const s=ws[j].state;s.lockTargetId=-1;s.lockGeneration=-1;s.lockElapsed=0;s.lockComplete=false;}
      }
    }
    return;
  }
  f.set(0,0,1).applyQuaternion(v.quaternion);
  v.flightAssistId=v.system.flightAssists ? (acquire(v,c.assistCone)?.id ?? -1) : -1;
  let current=v.system.units?.byId?.(v.flightLockId);
  if(press){
    if(current){v.flightLockId=-1;current=null;}
    else {
      current=acquire(v,c.lockCone);
      if(current){v.flightLockId=current.id;v.flightLockGeneration=current.generation??0;}
    }
    v.flightLockTimer=0;v.flightLostLOS=0;
  }
  if(current && (!current.alive || (current.generation??0)!==v.flightLockGeneration)){current=null;v.flightLockId=-1;}
  if(current){
    if(eligible(v,current,Math.cos(c.retainCone*Math.PI/180))!==false){v.flightLostLOS=0;v.flightLockTimer+=dt;}
    else v.flightLostLOS+=dt;
    if(v.flightLostLOS>c.losGrace){v.flightLockId=-1;current=null;}
  }
  v.flightLockState=current?(v.flightLockTimer>=c.lockDwell?'Locked':'Locking'):'';
  if(!current)v.flightLockTimer=0;
  const lockId=current?.id??-1, lockGen=current?.generation??-1, lockElapsed=v.flightLockTimer, lockComplete=v.flightLockState==='Locked';
  const seats=v.seats;
  for(let i=0;i<seats.length;i++){
    const ws=seats[i].weapons;
    for(let j=0;j<ws.length;j++){const s=ws[j].state;s.lockTargetId=lockId;s.lockGeneration=lockGen;s.lockElapsed=lockElapsed;s.lockComplete=lockComplete;}
  }
}
// Proportional navigation: acceleration follows LOS angular velocity.
export function navigateMissile(r,target,dt) {
  mLos.subVectors(target.position,r.position);
  const distance=mLos.length(),speed=r.velocity.length();
  if(distance<1||speed<1)return;
  const tuning=FLIGHT_CLASSES[r.flightClass || 'fighter'];
  const hull=target.vehicle || target;
  // The powered roll changes aspect faster than the close-range seeker can
  // track. Guidance remains PN until tracking is lost; it never reacquires.
  if(distance<tuning.missileEvadeRange && Math.abs(hull.flightRollRate||0)>tuning.missileRollBreakRate){r.targetId=-1;return;}
  mVelNorm.copy(r.velocity).divideScalar(speed);
  mLosNorm.copy(mLos).divideScalar(distance);
  if(mVelNorm.dot(mLosNorm)<Math.cos(tuning.missileSeeker*Math.PI/180)){r.targetId=-1;return;}
  mRel.subVectors(target.velocity||ZERO_VEC,r.velocity);
  mOmega.crossVectors(mLos,mRel).divideScalar(distance*distance);
  const closing=Math.max(0,-mRel.dot(mLos)/distance);
  mAccel.crossVectors(mOmega,mVelNorm).multiplyScalar(tuning.missileNavigation*closing);
  mWanted.copy(r.velocity).addScaledVector(mAccel,dt).normalize();
  const angle=mVelNorm.angleTo(mWanted),cap=tuning.missileTurnRate*dt;
  if(angle>1e-7){mQTarget.setFromUnitVectors(mVelNorm,mWanted);mQ.slerpQuaternions(mQIdentity,mQTarget,Math.min(1,cap/angle));r.velocity.applyQuaternion(mQ);}

}

export function assistShot(v, direction, origin) {
  if(!v.system.flightAssists || v.flightAssistId<0)return;
  const t=v.system.units?.byId?.(v.flightAssistId);if(!t?.alive)return;
  if(t.aimPoint)t.aimPoint(point);else point.copy(t.position);
  d.subVectors(point,origin).normalize();
  if(direction.dot(d)>Math.cos(v.flightConfig.assistCone*Math.PI/180))direction.lerp(d,v.flightConfig.assistStrength).normalize();
}
