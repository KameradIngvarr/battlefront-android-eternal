// Persistent station, tow and creature state. Summary identities have their own
// ranges; these records repair missed changes and establish a late join without
// a snapshot. A creature that seizes (src/props.js AnimatedProp: the sarlacc's
// tentacles, the rancor) is the world's alone: its clip, when it started, and
// whom it holds since when, which the page follows and draws him from. A
// trap (src/traps.js, Endor's log traps) is the world's too: its phase (down,
// being hauled up, cocked, swinging) and the tick it began, which the page
// draws its clip from; its built state, health and team go as any building's.
import { cacheBuildingStateTeam } from './snapshot-records.js';
export const BUILDING_STATE_SCHEMA=7, TOW_STATE_SCHEMA=8, CREATURE_STATE_SCHEMA=9, CREATURE_STATE_ID=400000, TRAP_STATE_SCHEMA=10, TRAP_STATE_ID=500000;
const encode=new TextEncoder(),decode=new TextDecoder('utf-8',{fatal:true});
const buildingCache=new WeakMap(),creatureCache=new WeakMap(),trapCache=new WeakMap(),towCache=new WeakMap();
function encodePayload(value){const payload=encode.encode(JSON.stringify(value));if(payload.length>900)throw Error('World presentation record too large');return payload;}
function recordOf(id,generation,tick,schema,payload){return {kind:'summary',id,generation,tick,schema,payload};}
function sameArray(a,b){if(!a||a.length!==b.length)return false;for(let i=0;i<a.length;i++)if(a[i]!==b[i])return false;return true;}
export function captureWorldPresentation(game,tick,epoch){
  const records=[];
  const turrets=game.turretSeats?.turrets;
  const turretSet=turrets?.length?new Set(turrets):null;
  const buildings=game.live?.buildings;
  if(buildings){
    for(let index=0;index<buildings.length;index++){
      const b=buildings[index];
      if(turretSet?.has(b))continue;
      const state=b.state,health=Number.isFinite(b.health)?b.health:null,team=b.team||0,mode=b.mode??null,
        active=b.active||0,pulse=b.pulse||0,facing=b.facing||0,yaw=b.yaw||0,
        servedHealth=b.servedHealth||false,servedAmmo=b.servedAmmo||false;
      let cached=buildingCache.get(b);
      if(!cached||cached.index!==index||cached.state!==state||cached.health!==health||cached.team!==team
        ||cached.mode!==mode||cached.active!==active||cached.pulse!==pulse||cached.facing!==facing
        ||cached.yaw!==yaw||cached.servedHealth!==servedHealth||cached.servedAmmo!==servedAmmo){
        const payload=encodePayload([index,state,health,team,mode,active,pulse,facing,yaw,servedHealth,servedAmmo]);
        cacheBuildingStateTeam(payload,state,team);
        cached={index,state,health,team,mode,active,pulse,facing,yaw,servedHealth,servedAmmo,payload};
        buildingCache.set(b,cached);
      }
      records.push(recordOf(200000+index,epoch,tick,7,cached.payload));
    }
  }
  const animated=game.live?.animated;
  if(animated){
    for(let index=0;index<animated.length;index++){
      const prop=animated[index];
      if(!prop.grabs?.length||!(prop.slot>=0))continue;
      const s=prop.state();
      let cached=creatureCache.get(prop);
      if(!cached||cached.index!==index||!sameArray(cached.state,s)){
        const payload=encodePayload([index,...s]);
        cached={index,state:s,payload};
        creatureCache.set(prop,cached);
      }
      records.push(recordOf(CREATURE_STATE_ID+index,epoch,tick,CREATURE_STATE_SCHEMA,cached.payload));
    }
  }
  const traps=game.live?.traps;
  if(traps){
    for(let index=0;index<traps.length;index++){
      const trap=traps[index];
      const s=trap.stateRecord();
      let cached=trapCache.get(trap);
      if(!cached||cached.index!==index||!sameArray(cached.state,s)){
        const payload=encodePayload([index,...s]);
        cached={index,state:s,payload};
        trapCache.set(trap,cached);
      }
      records.push(recordOf(TRAP_STATE_ID+index,epoch,tick,TRAP_STATE_SCHEMA,cached.payload));
    }
  }
  const vehicles=game.vehicles?.vehicles;
  if(vehicles){
    for(let i=0;i<vehicles.length;i++){
      const v=vehicles[i];
      if(!v.alive)continue;
      const target=vehicles[v.towTarget];
      const id=v.aiTarget.id,targetId=target?.aiTarget.id||0,targetGen=target?.aiTarget.generation||0;
      const lx=v.towLocal?.x??0,ly=v.towLocal?.y??0,lz=v.towLocal?.z??0;
      const leg=v.towLeg||'',angle=v.towAngle||0,winding=v.towWinding||0;
      let cached=towCache.get(v);
      if(!cached||cached.id!==id||cached.targetId!==targetId||cached.targetGen!==targetGen
        ||cached.lx!==lx||cached.ly!==ly||cached.lz!==lz||cached.leg!==leg
        ||cached.angle!==angle||cached.winding!==winding){
        const payload=encodePayload([id,targetId,targetGen,[lx,ly,lz],leg,angle,winding]);
        cached={id,targetId,targetGen,lx,ly,lz,leg,angle,winding,payload};
        towCache.set(v,cached);
      }
      records.push(recordOf(300000+id,v.aiTarget.generation,tick,8,cached.payload));
    }
  }
  return records;
}
export function applyWorldPresentation(game,record){
  if(!(record.payload instanceof Uint8Array)||record.payload.length>900)throw Error('Invalid world presentation');
  const a=JSON.parse(decode.decode(record.payload));if(!Array.isArray(a))throw Error('Invalid world presentation');
  if(record.schema===7){
    if(a.length!==11||!Number.isSafeInteger(a[0])||record.id!==200000+a[0]||!['built','unbuilt','destroyed'].includes(a[1])||a.slice(3,4).concat(a.slice(5,9)).some(n=>!Number.isFinite(n))||a[2]!==null&&!Number.isFinite(a[2])||![null,'idle','waiting','active'].includes(a[4])||typeof a[9]!=='boolean'||typeof a[10]!=='boolean')throw Error('Invalid building state');
    const b=game.live?.buildings[a[0]];if(!b||(game.turretSeats?.turrets||[]).includes(b))throw Error('Missing building prerequisite');
    if(b.state!==a[1])b.show(a[1]);b.health=a[2]??Infinity;b.team=a[3];
    for(const [i,key]of ['mode','active','pulse','facing','yaw','servedHealth','servedAmmo'].entries())b[key]=a[i+4];
    return true;
  }
  if(record.schema===CREATURE_STATE_SCHEMA){
    if(a.length!==8||a.some(n=>!Number.isFinite(n))||!Number.isSafeInteger(a[0])||record.id!==CREATURE_STATE_ID+a[0]||!Number.isSafeInteger(a[1])||a[1]<0||a[1]>4||a.slice(4,6).some(n=>!Number.isSafeInteger(n)||n<0)||a[6]<-1||a[6]>2)throw Error('Invalid creature state');
    const prop=game.live?.animated?.[a[0]];if(!prop?.grabs?.length)throw Error('Missing creature prerequisite');
    return prop.adopt(a.slice(1),game.units);
  }
  if(record.schema===TRAP_STATE_SCHEMA){
    if(a.length!==4||a.some(n=>!Number.isSafeInteger(n))||record.id!==TRAP_STATE_ID+a[0]||a[1]<0||a[1]>3||a[2]<0||a[3]<0||a[3]>1)throw Error('Invalid trap state');
    const trap=game.live?.traps?.[a[0]];if(!trap)throw Error('Missing trap prerequisite');
    return trap.adopt(a.slice(1));
  }
  if(record.schema!==8||a.length!==7||a.slice(0,3).some(n=>!Number.isSafeInteger(n)||n<0)||record.id!==300000+a[0]||!Array.isArray(a[3])||a[3].length!==3||a[3].some(n=>!Number.isFinite(n))||typeof a[4]!=='string'||a[4].length>128||a.slice(5).some(n=>!Number.isFinite(n)))throw Error('Invalid tow state');
  const vs=game.vehicles?.vehicles||[],v=vs.find(v=>v.aiTarget.id===a[0]&&v.aiTarget.generation===record.generation);if(!v)return false;
  const target=vs.find(v=>v.aiTarget.id===a[1]&&v.aiTarget.generation===a[2]);if(a[1]&&!target)return false;
  v.towTarget=target?vs.indexOf(target):-1;v.towLocal.fromArray(a[3]);v.towLeg=a[4];v.towAngle=a[5];v.towWinding=a[6];return true;
}
