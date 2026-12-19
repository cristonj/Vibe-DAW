// Moving color, pointer bounce and offscreen pausing for the wordmark. Without this script the
// letters still rise, wave and beat from wordmark.css. Nothing here runs per frame.
const brand = document.currentScript.src;
for (const word of document.querySelectorAll(".vibe-layered")) {
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");

  // Hand the color over to the masks once they are all ready. A mask that can't load, as from
  // file:, would hide its letter, so keep the drawn letters then.
  if (CSS.supports("mask-size: 1cqw")) {
    Promise.all(["v", "i", "b", "e"].map(name => {
      const image = new Image();
      image.crossOrigin = "anonymous"; // Masks load with CORS. Share the request and its result.
      image.src = new URL(`${name}-mask.svg`, brand);
      return image.decode();
    })).then(() => word.dataset.flow = "", () => {});
  }

  // Bounce a letter with its glow. A class rather than :hover, so it finishes.
  word.addEventListener("pointerover", event => {
    if (!reduced.matches) event.target.closest(".vibe-letter")?.classList.add("bop");
  });
  word.addEventListener("animationend", event => {
    if (event.animationName === "vibe-bop") event.target.classList.remove("bop");
  });
  reduced.addEventListener("change", () => {
    word.querySelectorAll(".bop").forEach(letter => letter.classList.remove("bop"));
  });

  let visible = true;
  const update = () => {
    word.dataset.motion = visible && !document.hidden ? "running" : "paused";
  };
  new IntersectionObserver(entries => {
    visible = entries.at(-1).isIntersecting;
    update();
  }, { rootMargin: "160px" }).observe(word);
  document.addEventListener("visibilitychange", update);
}
