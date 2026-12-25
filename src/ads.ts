// Banner ad unit IDs.
//
// Debug/test builds always use Google's official test units, so tapping or
// viewing ads while developing can never count as invalid traffic on the real
// AdMob account. Release builds use the live units for Trailkeeper in AdMob
// account pub-8720815874378650 (filled in when its AdMob app is made).
const TEST = {
  android: "ca-app-pub-3940256099942544/9214589741",
  ios: "ca-app-pub-3940256099942544/2435281174",
};

const LIVE = {
  android: "ca-app-pub-8720815874378650/1904208529",
  ios: "ca-app-pub-8720815874378650/3572513414",
};

// Tauri sets TAURI_ENV_DEBUG=true for `tauri dev` and `tauri build --debug`.
const debugBuild = import.meta.env.DEV || import.meta.env.TAURI_ENV_DEBUG === "true";

export const BANNER_AD_UNIT = debugBuild || LIVE.android.startsWith("__") || LIVE.ios.startsWith("__") ? TEST : LIVE;
