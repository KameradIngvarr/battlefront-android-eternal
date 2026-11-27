import "./android.css";
import { androidRequest } from "./platform.js";

const mib = (bytes) => (bytes / 1048576).toFixed(0) + " MiB";

export async function androidSetup() {
  document.documentElement.classList.add("bfe-android");
  const params = new URLSearchParams(location.search);
  const status = await androidRequest("status");
  if (params.has("androidProbe") && typeof status.webView === "string") {
    const { runProbe } = await import("./probe.js");
    await runProbe(status);
    return false;
  }
  const gl = document.createElement("canvas").getContext("webgl2");
  if (!isSecureContext || !globalThis.crypto?.subtle || !globalThis.Worker || !gl) {
    throw new Error("This device needs an updated Android System WebView with secure contexts, Workers and WebGL 2.");
  }
  gl.getExtension("WEBGL_lose_context")?.loseContext();
  if (status.mounted && !params.has("androidSetup")) return true;

  document.querySelector("#hud").hidden = true;
  const panel = document.createElement("main");
  panel.className = "bfe-android-setup";
  const heading = document.createElement("h1");
  heading.textContent = "Battlefront Eternal";
  const help = document.createElement("p");
  help.textContent = "Export prepared game data in Battlefront Eternal on your PC. Copy the .bfepack to this device, then select it here.";
  const report = document.createElement("p");
  report.setAttribute("role", "status");
  const space = document.createElement("p");
  const meter = document.createElement("progress");
  const buttons = document.createElement("div");
  const button = (label, op) => {
    const el = document.createElement("button");
    el.textContent = label;
    el.addEventListener("click", () => {
      el.disabled = true;
      androidRequest(op).then(render).catch(failed);
    });
    buttons.append(el);
    return el;
  };
  const choose = button("Choose .bfepack", "pick");
  const cancel = button("Cancel import", "cancel");
  const play = button("Continue to menu", "play");
  panel.append(heading, help, report, space, meter, buttons);
  document.body.append(panel);
  let last = status;
  function render(next) {
    last = next;
    report.textContent = next.error || next.phase ||
      (next.ready ? "Verified content export v" + next.version + " is ready." : "Import game data to begin.");
    space.textContent = "Free space " + mib(next.free) +
      (next.total ? " · " + mib(next.done) + " of " + mib(next.total) : "");
    meter.hidden = !next.copying;
    if (next.total > 0) {
      meter.max = next.total;
      meter.value = next.done;
    } else meter.removeAttribute("value");
    choose.hidden = next.busy;
    cancel.hidden = !next.copying;
    play.hidden = !next.ready || next.busy;
    choose.disabled = cancel.disabled = play.disabled = false;
  }
  function failed(error) {
    render(last);
    report.textContent = error.message;
  }
  render(status);
  let alive = true;
  window.addEventListener("pagehide", () => { alive = false; }, { once: true });
  window.addEventListener("bfe-android-back", (event) => {
    if (last.ready && !last.busy) {
      event.preventDefault();
      play.click();
    }
  });
  async function refresh() {
    if (!alive) return;
    try { render(await androidRequest("status")); } catch (error) { failed(error); }
    if (alive) setTimeout(refresh, 400);
  }
  setTimeout(refresh, 400);
  return false;
}
