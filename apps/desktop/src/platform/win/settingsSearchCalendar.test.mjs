import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { registerHooks } from "node:module";
import test from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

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

globalThis.window = { __ardiaHost: { bootstrap: { windowId: "settings", profileId: "default", startup: false, launchConfig: {}, capabilities: ["ArdiaApp.postNotification"] }, invoke: async () => null, call: async () => "null", onEvent: () => () => {} } };
const { mount } = await import("../../../../browser/src/test-hooks.mjs");
const { PLATFORM_FEATURES } = await import("../../../../browser/src/lib/platformFeatures");
const { DEFAULT_SETTINGS } = await import("../../../../browser/src/state/settings/settings");
const { CalendarSection } = await import("../../../../browser/src/components/settings/panes/CalendarSection");
const { settingsResults } = await import("../../../../browser/src/components/settings/SettingsSearch");
const { UnshownSettingsProvider } = await import("../../settingsForm.tsx");
const { SETTINGS, sectionEntries, settingUnavailable } = await import("../../settingsIndex.ts");
delete globalThis.window;

const CALENDAR_ROWS = sectionEntries("automations", "Calendar").map((entry) => entry.id);

function settingsWindow(t) {
  const mounted = mount(() => UnshownSettingsProvider({ children: null }));
  t.after(() => mounted.unmount());
  return (query) => settingsResults(query, mounted.value.props.value);
}

test("Windows Settings search leaves out the Calendar rows, which Settings › Automations never draws on Windows", (t) => {
  assert.equal(PLATFORM_FEATURES.calendar, false, "the test loads the Windows build's modules");
  assert.equal(renderToStaticMarkup(createElement(CalendarSection)), "", "Windows draws no Calendar section");
  assert.equal(settingUnavailable("automations.meetingAlertCondition"), false, "the engine can post notifications, so only the Calendar rule hides Show alerts");
  const search = settingsWindow(t);
  for (const query of ["calendar", "meeting alert", "countdown", "calendar preview", "group tabs for meetings", "show alerts"]) {
    assert.deepEqual(search(query).map((hit) => hit.entry.id).filter((id) => CALENDAR_ROWS.includes(id)), [], query);
  }
  assert.ok(search("live folders").some((hit) => hit.entry.id === "automations.liveFolders"), "the rest of Automations stays searchable");
  assert.equal(search("favicons").find((hit) => hit.entry.id === "appearance.minimalismPinnedIcons")?.entry.needs, "Turn on Minimalism mode to use this", "a hint Windows can act on still lists its row");
});

test("every hint Windows search can show sits on a row whose rule reads a setting or window state", () => {
  const readsState = (entry) => {
    let read = false;
    const watched = (target) => new Proxy(target, { get: (object, key) => ((read = true), object[key]) });
    entry.shown?.(watched({ ...DEFAULT_SETTINGS }), watched({ top: false }));
    return read;
  };
  const hinted = SETTINGS.filter((entry) => entry.needs && !settingUnavailable(entry.id));
  assert.ok(hinted.some((entry) => entry.id === "appearance.minimalismPinnedIcons"));
  assert.deepEqual(hinted.filter((entry) => !readsState(entry)).map((entry) => entry.id), [], "a rule that reads nothing is fixed on this platform, so its hint can't be acted on");
});
