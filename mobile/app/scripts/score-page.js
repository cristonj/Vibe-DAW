// One offline renderer in the iOS WebView and web demo. Playback only changes
// a highlight. Rebuilding a large page on every transport tick stalls the UI.
(function () {
  const post = (message) => {
    if (window.ReactNativeWebView)
      window.ReactNativeWebView.postMessage(JSON.stringify(message));
    else if (parent !== window) parent.postMessage({ score: message }, "*");
  };
  let view,
    loaded,
    active = -1,
    follow = false,
    current = [],
    pending = Promise.resolve(),
    job = 0;
  const showBar = (index, track) => {
    active = index;
    follow = track;
    current.forEach((g) => g.classList.remove("now"));
    current = (view?.GraphicSheet?.MeasureList?.[index] || [])
      .map((m) => m?.getSVGGElement())
      .filter(Boolean);
    current.forEach((g) => g.classList.add("now"));
    if (!track || !current.length) return;
    const box = current[0].getBoundingClientRect();
    const last = current[current.length - 1].getBoundingClientRect();
    if (
      box.top < 0 ||
      box.bottom > innerHeight ||
      last.bottom > innerHeight ||
      box.right > innerWidth ||
      box.left < 0
    )
      window.scrollTo(
        Math.max(0, scrollX + box.left - 20),
        Math.max(0, scrollY + box.top - 40),
      );
  };
  window.highlight = showBar;
  function bind() {
    view.GraphicSheet.MeasureList.forEach((staves, i) =>
      staves.forEach((m) => {
        const g = m?.getSVGGElement();
        if (!g) return;
        g.setAttribute("data-bar", i);
        g.onclick = () => post({ type: "bar", index: i });
      }),
    );
    showBar(active, follow);
  }
  window.showScore = (xml, dark, zoom) => {
    const token = ++job;
    document.documentElement.classList.toggle("dark", !!dark);
    pending = pending
      .then(async () => {
        if (token !== job) return;
        if (!view) {
          view = new opensheetmusicdisplay.OpenSheetMusicDisplay("score", {
            backend: "svg",
            autoResize: false,
            drawTitle: false,
            drawComposer: false,
            drawPartNames: true,
            drawPartAbbreviations: false,
            autoBeam: true,
            drawingParameters: "compacttight",
          });
          view.EngravingRules.PageTopMarginNarrow = 4;
        }
        view.zoom = (0.75 * (zoom || 100)) / 100;
        document.getElementById("score").style.minWidth =
          Math.round(300 * view.zoom) + "px";
        if (loaded !== xml) {
          await view.load(xml);
          loaded = xml;
        }
        if (token !== job) return;
        view.render();
        bind();
        post({ type: "rendered" });
      })
      .catch((e) => {
        view = null;
        loaded = null;
        if (token === job)
          post({ type: "error", message: String(e?.message || e) });
      });
  };
  let resize;
  window.addEventListener("resize", () => {
    clearTimeout(resize);
    resize = setTimeout(() => {
      if (loaded)
        window.showScore(
          loaded,
          document.documentElement.classList.contains("dark"),
          (view.zoom * 100) / 0.75,
        );
    }, 120);
  });
  window.addEventListener("message", (e) => {
    if (parent === window || e.source !== parent) return;
    const msg = e.data;
    if (msg?.type === "score") window.showScore(msg.xml, msg.dark, msg.zoom);
    if (msg?.type === "cursor") showBar(msg.index, msg.follow);
  });
  post({ type: "ready" });
})();
