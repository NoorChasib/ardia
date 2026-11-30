import assert from "node:assert/strict";
import test from "node:test";

const capabilities = [];
const host = {
  bootstrap: { windowId: "main", profileId: "default", startup: false, launchConfig: {}, capabilities },
  invoke: async (method) => (method === "ArdiaUpdates.status" ? { phase: "idle", version: null, reason: null, kind: "deb", run: 0 } : null),
  call: async () => "null",
  onEvent: () => () => {},
};
globalThis.window = { __ardiaHost: host };
const { SELF_UPDATE_METHODS } = await import("../../hostCapabilities.ts");
capabilities.push(...SELF_UPDATE_METHODS);
const index = await import("../../settingsIndex.ts");
const { linuxUpdater } = await import("./hostUpdates.ts");
delete globalThis.window;

test("Settings search lists Install updates automatically only once the engine says this install updates itself", async () => {
  const listed = () => index.settingsIndexWith({}).some((item) => item.entry.id === "general.autoUpdate");
  assert.ok(index.SETTINGS_INDEX.some((item) => item.entry.id === "general.autoUpdate"), "the engine offers self-update");
  assert.equal(index.settingUnavailable("general.autoUpdate"), true, "the pane hides the row until the install kind is known");
  assert.equal(listed(), false);
  const updater = linuxUpdater({ host, appVersion: () => "0.2.45", read: () => null, write: () => {}, ask: async () => false, tell: async () => {}, offer: () => {}, offerInstall: () => {}, ready: () => {}, managed: async () => {}, open: () => false, now: () => 1_000 });
  await updater.methods.updaterState();
  assert.equal(index.settingUnavailable("general.autoUpdate"), false);
  assert.equal(listed(), true);
});
