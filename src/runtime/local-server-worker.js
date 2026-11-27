import { createGame } from '../game.js';
import { createLocalServer } from './local-server.js';
import { contentHash } from './content-hash.js';
import { FixedClock } from './fixed-clock.js';
import { worldState } from './world-state.js';

// Recover short scheduler stalls at the original battle speed. Bound both
// a single batch (to let input through) and the backlog under sustained load.
let clock;
let server=null,timer=null,last=0,initializing=false;
let runId = 0;
const catchUp = new MessageChannel();
catchUp.port1.onmessage = ({ data }) => { if (data === runId) pump(); };
const send=(channel,payload)=>self.postMessage({channel,payload},payload instanceof ArrayBuffer?[payload]:[]);
function fail(error){clearTimeout(timer);server?.dispose();send('events',JSON.stringify({type:'gameplay-error',message:error.message}));}
function pump(){
  if(!server?.running)return;
  try{
    const now = performance.now();
    const steps = clock.advance((now - last) / 1000, () => server.stepWorld());
    last = now;
    // Publish the newest state once per turn. Combat events and input edges
    // are still captured and consumed on every simulation step.
    if (steps) server.publish(clock.dropped);
    const untilNextTick = (clock.dt - (clock.elapsed - clock.time)) * 1000;
    const workMs = performance.now() - now;
    const wait = untilNextTick - workMs;
    // A nested setTimeout(0) still waits at least 4 ms in WebView. When a
    // tick is due now, queue a task instead, so input can still run between
    // batches without spending part of every catch-up turn waiting.
    if (wait <= 0) { timer = null; catchUp.port2.postMessage(runId); }
    else timer = setTimeout(pump, wait);
  }catch(error){fail(error);}
}
let messages=Promise.resolve();
self.onmessage=({data})=>{messages=messages.then(async()=>{
  if(data.type==='init'){
    if(server||initializing)throw Error('Local world already initialized');initializing=true;
    if(await contentHash(data.query)!==data.content)throw Error('Local content changed during loading');
    const game=await createGame({query:data.query,headless:true,localWorld:true,savedSettings:data.settings});
    const {stride} = game.worldClock;
    clock = new FixedClock({ stride, maxSteps: 8, budget: .025, maxDebt: 16 });
    // The Android page normally draws at 30 FPS. The worker still runs
    // every gameplay tick, but the page can interpolate 30 Hz snapshots.
    const snapshotInterval = Math.max(stride, import.meta.env.MODE === 'android' ? 2 : 1);
    server=await createLocalServer(game,{name:data.playerName,send,snapshotInterval});
    self.__bf=game;self.__server=server;
    server.welcome();return;
  }
  if(!server)throw Error('Local world not initialized');
  const before=server.running;
  // Debug state is deliberately outside the entity protocol, available only
  // on this local transport for deterministic parity checks.
  if(typeof data.payload==='string'){
    const m=JSON.parse(data.payload);
    if(m.type==='call'&&m.method==='worldState'){send('events',JSON.stringify({type:'reply',id:m.id,state:worldState(server.game)}));return;}
  }
  server.receive(data.channel,data.payload);
  if(server.running&&!before){clock.tick=server.game.worldClock.tick;clock.rebase();last=performance.now();timer=setTimeout(pump,0);}
  if(!server.running&&before){runId++;clearTimeout(timer);timer=null;}
}).catch(fail);};
