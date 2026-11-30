import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { registerHooks } from "node:module";
import test from "node:test";

const browserSource = new URL("../../../../browser/src/", import.meta.url).href;
const desktopSource = new URL("../../", import.meta.url).href;
const adapters = new Map(
  [
    ["components/settings/settingsIndex.ts", "settingsIndex.ts"],
    ["components/settings/Form.tsx", "settingsForm.tsx"],
    ["state/settings/paneData.ts", "credentialPaneData.ts"],
  ].map(([shared, adapter]) => [new URL(shared, browserSource).href, new URL(adapter, desktopSource).href]),
);
const adapterFiles = new Set(adapters.values());
const WIN_TWINS = [".win.tsx", ".win.ts", ".desktop.tsx", ".desktop.ts", ".web.tsx", ".web.ts"];
registerHooks({
  resolve(specifier, context, next) {
    const resolved = next(specifier, context);
    const adapter = adapters.get(resolved.url);
    if (adapter) return adapterFiles.has(context.parentURL) ? resolved : { ...resolved, url: adapter };
    if (!resolved.url.startsWith(browserSource) || /\.[cm]?[jt]sx?$/.test(specifier)) return resolved;
    const base = resolved.url.replace(/\.tsx?$/, "");
    const twin = WIN_TWINS.map((suffix) => base + suffix).find((url) => existsSync(new URL(url)));
    return twin ? { ...resolved, url: twin } : resolved;
  },
});

const capabilities = [];
const host = {
  bootstrap: { windowId: "settings", profileId: "default", startup: false, launchConfig: {}, capabilities },
  invoke: async (method) => {
    if (method === "ArdiaUpdates.status") return { phase: "idle", kind: "installer", reason: null, run: 0, version: null, build: null, bytes: null, current: { version: "0.2.45", build: 7000 }, background: false, isolated: false, testFeed: false };
    throw new Error(`unexpected ${method}`);
  },
  call: async () => "null",
  onEvent: () => () => {},
};
globalThis.window = { __ardiaHost: host };
const { WINDOWS_UPDATE_METHODS, windowsUpdater } = await import("./hostUpdates.ts");
capabilities.push(...WINDOWS_UPDATE_METHODS);
const { linuxUpdater } = await import("../linux/hostUpdates.ts");
const quiet = () => {};
const windows = windowsUpdater({ host, read: () => null, write: quiet, pointToRelease: quiet, tell: async () => {}, offer: quiet, offerInstall: quiet, ready: quiet, open: quiet, now: () => 1_000 });
const linuxHost = { bootstrap: { windowId: "settings", capabilities: [] }, invoke: async () => null, call: async () => "null", onEvent: () => () => {} };
const linux = linuxUpdater({ host: linuxHost, appVersion: () => "0.2.45", read: () => null, write: quiet, ask: async () => false, tell: async () => {}, offer: quiet, offerInstall: quiet, ready: quiet, managed: async () => {}, open: () => false, now: () => 1_000 });
const nativeUpdater = { current: windows.methods, asked: 0 };
globalThis.acTestNativeModules = {
  ArdiaUpdater: {
    updaterState: () => {
      nativeUpdater.asked++;
      return nativeUpdater.current.updaterState();
    },
  },
};
const { mount } = await import("../../../../browser/src/test-hooks.mjs");
const { PLATFORM_FEATURES } = await import("../../../../browser/src/lib/platformFeatures");
const { updater } = await import("../../../../browser/src/state/settings/paneData");
const { cached, load, store } = await import("../../../../browser/src/state/settings/resources");
const { settingsResults } = await import("../../../../browser/src/components/settings/SettingsSearch");
const { UnshownSettingsProvider } = await import("../../settingsForm.tsx");
delete globalThis.window;

function settingsWindow(t) {
  const mounted = mount(() => UnshownSettingsProvider({ children: null }));
  t.after(() => mounted.unmount());
  return (query) => settingsResults(query, mounted.value.props.value).map((hit) => hit.entry.id);
}

test("Windows Settings search leaves out Update channel, which General › Updates never draws on Windows", async (t) => {
  assert.equal(PLATFORM_FEATURES.calendar, false, "the test loads the Windows build's modules");
  const state = await load(updater, []);
  assert.equal(state.available, true);
  assert.equal(state.configured, true);
  assert.equal(state.channel, undefined, "Windows has one update feed, so its updater offers no channel");
  const search = settingsWindow(t);
  for (const query of ["channel", "nightly", "update channel"]) assert.equal(search(query).includes("general.updateChannel"), false, query);
  assert.ok(search("install updates automatically").includes("general.autoUpdate"), "the rest of General › Updates stays searchable");
});

test("the Settings window asks for the updater itself and keeps Update channel wherever it offers channels, as Linux's and the Mac's do", async (t) => {
  await load(updater, []);
  store(updater, [], undefined);
  nativeUpdater.current = linux.methods;
  nativeUpdater.asked = 0;
  const search = settingsWindow(t);
  assert.equal(nativeUpdater.asked, 1, "mounting Settings on any pane asks for the updater state");
  const linuxState = await load(updater, []);
  assert.equal(nativeUpdater.asked, 1);
  assert.deepEqual(cached(updater, []), linuxState);
  assert.equal(linuxState.channel, "stable");
  assert.ok(search("channel").includes("general.updateChannel"));
  store(updater, [], { ...linuxState, configured: false });
  assert.ok(search("channel").includes("general.updateChannel"), "an updater that isn't set up still shows its channel");
  store(updater, [], { available: false });
  assert.equal(search("channel").includes("general.updateChannel"), false, "a build without updates draws no Update channel row either");
});
