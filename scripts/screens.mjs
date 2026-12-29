// The screens scripts/pixel_check.mjs compares with their baselines
// (tests/screens/NAME.png). Each is reached from a fresh page
// at `view`'s size in `theme`, through the GUI driver (`d`: the
// window.pixtorium calls, W-22) and the page's widget elements (W-26).
// To add a screen, add an entry and run `pixel_check.mjs --update NAME`.
//
// `fresh`: a first start (the welcome shows). `tolerance`: how many
// pixels may differ (by more than a little in a channel) before it fails.

const sample = async (d) => {
  await d("click('Try a sample')");
};

export const screens = [
  { name: "welcome", fresh: true, steps: async () => {} },
  { name: "sample-photo", steps: sample },
  // AS-148: with no key, the panel points at the desktop app.
  { name: "assistant-no-key", steps: async (d) => { await sample(d); await d("click('Assistant')"); } },
  {
    name: "levels-panel",
    steps: async (d) => {
      await sample(d);
      await d("key('Ctrl+K')");
      await d("type('Levels')");
      await d("key('Enter')");
    },
  },
  {
    name: "gradient-map-preview",
    steps: async (d) => {
      await sample(d);
      await d("key('Ctrl+K')");
      await d("type('Gradient map')");
      await d("key('Enter')");
    },
  },
  {
    name: "zoomed-out",
    steps: async (d) => {
      await sample(d);
      await d("key('Ctrl+Minus')");
      await d("key('Ctrl+Minus')");
    },
  },
  { name: "adjust-menu-light", theme: "light", steps: async (d) => { await sample(d); await d("click('Adjust')"); } },
  {
    name: "light-panel-histogram",
    steps: async (d) => {
      await sample(d);
      await d("key('Ctrl+K')");
      await d("type('Light')");
      await d("key('Enter')");
    },
  },
  {
    name: "color-mixer-panel",
    steps: async (d) => {
      await sample(d);
      await d("key('Ctrl+K')");
      await d("type('Color mixer')");
      await d("key('Enter')");
    },
  },
  {
    name: "gradient-selection-dialog",
    steps: async (d) => {
      await sample(d);
      await d("click('Select')");
      await d("click('Gradient…')");
    },
  },
  {
    name: "clipping-overlay",
    steps: async (d) => {
      await sample(d);
      await d("click('View')");
      await d("click('Show')");
      await d("click('Show clipping')");
    },
  },
  { name: "phone", view: { width: 390, height: 800 }, steps: sample },
  {
    name: "phone-light-panel",
    view: { width: 390, height: 800 },
    steps: async (d) => {
      await sample(d);
      await d("key('Ctrl+K')");
      await d("type('Light')");
      await d("key('Enter')");
    },
  },
];
