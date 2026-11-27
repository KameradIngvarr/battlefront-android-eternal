import transcoderBinary from "three/addons/libs/basis/basis_transcoder.wasm?url";

const tone = "/__bfe_probe/tone.wav";

function withTimeout(run) {
  let timer;
  return Promise.race([run, new Promise((_, reject) => {
    timer = setTimeout(() => reject(new Error("probe timed out")), 10000);
  })]).finally(() => clearTimeout(timer));
}

export async function runProbe(status) {
  const output = document.createElement("pre");
  output.className = "bfe-android-setup";
  document.querySelector("#hud").hidden = true;
  document.body.append(output);
  const report = (name, value) => {
    const line = name + " " + JSON.stringify(value);
    output.textContent += line + "\n";
    console.info("BFE Android probe " + line);
  };
  const check = async (name, run) => {
    try { report(name, await withTimeout(Promise.resolve().then(run))); }
    catch (error) { report(name, { error: error.message }); }
  };
  report("bridge", { webView: status.webView, ready: status.ready, secure: isSecureContext, isolated: crossOriginIsolated });
  await check("sha256", async () => (await crypto.subtle.digest("SHA-256", new Uint8Array([1]))).byteLength);
  await check("module-worker", async () => {
    const worker = new Worker(new URL("./probe-worker.js", import.meta.url), { type: "module" });
    try {
      const buffer = Uint8Array.of(41).buffer;
      const roundTrip = new Promise((resolve, reject) => {
        worker.onmessage = ({ data }) => resolve(new Uint8Array(data)[0]);
        worker.onerror = reject;
      });
      worker.postMessage(buffer, [buffer]);
      return { detached: buffer.byteLength === 0, returned: await withTimeout(roundTrip) };
    } finally { worker.terminate(); }
  });
  await check("webgl2", () => {
    const gl = document.createElement("canvas").getContext("webgl2");
    if (!gl) throw new Error("WebGL 2 unavailable");
    const ext = gl.getExtension("WEBGL_debug_renderer_info");
    const renderer = gl.getParameter(ext?.UNMASKED_RENDERER_WEBGL ?? gl.RENDERER);
    gl.getExtension("WEBGL_lose_context")?.loseContext();
    return renderer;
  });
  await check("basis-wasm", async () => {
    const response = await fetch(transcoderBinary);
    const module = await WebAssembly.compileStreaming(response);
    return { status: response.status, exports: WebAssembly.Module.exports(module).length };
  });
  for (const [method, range] of [["GET", "bytes=0-3"], ["GET", "bytes=16040-"], ["GET", "bytes=16040-16043"], ["GET", "bytes=-4"],
    ["HEAD", "bytes=0-3"], ["GET", "bytes=16044-"], ["GET", "bytes=1-3,4-5"]]) {
    await check("range", async () => {
      const response = await fetch(tone, { method, headers: { Range: range } });
      const body = [...new Uint8Array(await response.arrayBuffer())];
      return { method, range, status: response.status, header: response.headers.get("Content-Range"), bytes: body.length, body: body.slice(0, 8) };
    });
  }
  await check("media-seek", async () => {
    const audio = new Audio();
    audio.preload = "auto";
    const loaded = new Promise((resolve, reject) => {
      audio.onloadedmetadata = resolve;
      audio.onerror = () => reject(new Error("media error " + audio.error?.code));
    });
    audio.src = tone;
    try {
      await withTimeout(loaded);
      await withTimeout(new Promise((resolve) => { audio.onseeked = resolve; audio.currentTime = 0.75; }));
      return { duration: audio.duration, position: audio.currentTime };
    } finally {
      audio.removeAttribute("src");
      audio.load();
    }
  });
  await check("audio-worklet", async () => {
    const context = new AudioContext();
    try {
      await context.audioWorklet.addModule(new URL("../audio/worklets/meter.js", import.meta.url));
      return { loaded: true, state: context.state };
    } finally { await context.close(); }
  });
}
