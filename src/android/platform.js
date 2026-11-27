export const isAndroid = import.meta.env?.MODE === "android" && typeof globalThis.bfeAndroid?.postMessage === "function";
export const androidSuspended = () => Boolean(globalThis.__bfeAndroidSuspended);

let serial = 0;
let bridge;
const pending = new Map();

export function androidRequest(op) {
  if (!bridge) {
    bridge = globalThis.bfeAndroid;
    bridge.onmessage = ({ data }) => {
      let reply;
      try { reply = JSON.parse(data); } catch { return; }
      if (!Number.isInteger(reply?.id) || typeof reply.ready !== "boolean" ||
          typeof reply.mounted !== "boolean" || typeof reply.busy !== "boolean") return;
      pending.get(reply.id)?.(reply);
    };
  }
  return new Promise((resolve, reject) => {
    const id = ++serial;
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(new Error("The Android app did not respond. Reopen Battlefront Eternal and try again."));
    }, 4000);
    pending.set(id, (result) => {
      clearTimeout(timer);
      pending.delete(id);
      resolve(result);
    });
    bridge.postMessage(JSON.stringify({ id, op }));
  });
}

export function adoptAndroidDefaults(settings) {
  if (!isAndroid || !settings.adoptGpuPreset(null, () => true)) return;
  settings.set("frameLimit", "30");
  settings.set("audioQuality", "original");
  settings.set("audioOutput", "stereo");
  settings.set("aiMode", "classic");
}

export const androidContentUrl = "/?androidSetup=1";
