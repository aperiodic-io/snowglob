// Classic script, loaded in <head> before first paint so the stored theme never flashes.
(function () {
  // The server answers extensionless paths with index.html; send the two that name another page there.
  var m = /^\/(docs|console)\/?$/.exec(location.pathname);
  if (m) location.replace("/" + m[1] + ".html" + location.hash);
  try {
    var t = localStorage.getItem("snowglob-theme");
    if (t === "light" || t === "dark") document.documentElement.dataset.theme = t;
  } catch (e) { /* storage blocked: follow the system */ }
  document.documentElement.classList.add("js");
})();
