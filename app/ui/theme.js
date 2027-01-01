// Color theme. Loaded in <head> without defer, so the right colors are set
// before the first paint. The choice is kept in localStorage as gc.theme:
//   auto  (default) follows the system: Dark when the system is in dark
//         mode, Green (the original look) otherwise
//   green the original dark green look
//   dark  neutral graphite, green only as accents
//   light light background
"use strict";

(function () {
  const KEY = "gc.theme";
  const CHOICES = ["auto", "green", "dark", "light"];
  const media = window.matchMedia ? window.matchMedia("(prefers-color-scheme: dark)") : null;

  function read() {
    const v = localStorage.getItem(KEY);
    return CHOICES.includes(v) ? v : "auto";
  }

  function resolve(choice) {
    if (choice !== "auto") return choice;
    return media && media.matches ? "dark" : "green";
  }

  function apply() {
    document.documentElement.dataset.theme = resolve(read());
  }

  function set(choice) {
    if (!CHOICES.includes(choice)) return;
    localStorage.setItem(KEY, choice);
    apply();
  }

  apply();
  if (media) {
    const onChange = () => { if (read() === "auto") apply(); };
    if (media.addEventListener) media.addEventListener("change", onChange);
    else if (media.addListener) media.addListener(onChange);
  }

  window.gcTheme = { get: read, set, resolve };
})();
