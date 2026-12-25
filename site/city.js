// One city for the page: a still picture first (it is in the HTML), then the app's own renderer
// (city-wasm.js) faded in over it once the page is idle. Both answer the same calls:
//   glideTo(path | null, {ms, zoom, yaw, pitch}), setLit([{path, colour}]), orbit, zoom,
//   project(path) -> {x, y, visible}, pick(x, y), resize()
// `host` holds the picture and may be moved in the page; `onframe(city)` runs after each picture.
(() => {
  const W = 2590, H = 1604, BOX = { x: 523, y: 231, w: 1652, h: 1144 };
  const at = (x, y) => ({ x: x * 1.4 - 118, y: y * 1.4 - 140 });
  const core = 'crates/ottospace-core/src/', app = 'crates/ottospace/';
  // The roofs the page names, in the still.
  const ROOFS = { [core + 'model.rs']: at(872, 452), [core + 'model/tests/prop.rs']: at(1057, 573), [app + 'src/main.rs']: at(1246, 573), [app + 'tests/e2e.rs']: at(1524, 440), 'docs/reference.md': at(714, 338) };
  function still(host, onframe, calm) {
    const img = host.querySelector('img'), whole = { x: BOX.x + BOX.w / 2, y: BOX.y + BOX.h / 2, zoom: 1 };
    let v = { ...whole }, me = 0;
    const k = () => img.offsetWidth / W / v.zoom, css = p => ({ x: host.clientWidth / 2 + (p.x - v.x) * k(), y: host.clientHeight / 2 + (p.y - v.y) * k() });
    const draw = () => { img.style.transform = `translate(${-v.x * k()}px,${-v.y * k()}px) scale(${1 / v.zoom})`; onframe(api); };
    const api = {
      resize: draw, setLit() {}, orbit() {}, zoom() {}, pick: () => null,
      project(path) { const p = ROOFS[path]; if (!p) return { x: 0, y: 0, visible: false }; const c = css(p); return { ...c, visible: c.x > 0 && c.y > 0 && c.x < host.clientWidth && c.y < host.clientHeight }; },
      glideTo(path, { ms = 1400, zoom = .3 } = {}) {
        const r = ROOFS[path], to = r ? { x: r.x, y: r.y + 60, zoom: Math.max(zoom, .55) } : whole, from = { ...v }, id = ++me, t0 = performance.now();
        if (!ms || calm()) { v = { ...to }; draw(); return Promise.resolve(true); }
        return new Promise(done => requestAnimationFrame(function step(now) {
          if (id !== me) return done(false);
          const t = Math.min((now - t0) / ms, 1), e = t < .5 ? 4 * t ** 3 : 1 - (-2 * t + 2) ** 3 / 2;
          v = { x: from.x + (to.x - from.x) * e, y: from.y + (to.y - from.y) * e, zoom: from.zoom * (to.zoom / from.zoom) ** Math.max(e, 0) };
          draw(); t < 1 ? requestAnimationFrame(step) : done(true);
        }));
      },
    };
    return api;
  }

  window.createCity = (host, { onframe = () => {}, calm = () => false } = {}) => {
    const first = still(host, c => onframe(c), calm); let now = first, last = [null, {}], lit = [];
    const city = {
      live: false,
      resize: () => now.resize(), project: p => now.project(p), pick: (x, y) => now.pick(x, y), orbit: (a, b) => now.orbit(a, b), zoom: (...a) => now.zoom(...a),
      glideTo(path, o = {}) { last = [path, o]; return now.glideTo(path, o); },
      setView(v) { now.setView?.(v); }, render() { now.render?.(); },
      setLit(l) { lit = l; now.setLit(l); },
      // The real one, in the still's place, looking where the still looks.
      async start(src) {
        await new Promise((ok, no) => { const s = document.createElement('script'); s.src = src; s.onload = ok; s.onerror = () => no(Error('no ' + src)); document.head.append(s); });
        const canvas = document.createElement('canvas'); canvas.className = 'live'; host.append(canvas);
        try {
          let up = false; const real = await createLiveCity(canvas, {
            onframe: c => { if (up) onframe(c); },
            // The browser took the GPU back (a phone's sleeping tab): the still again.
            onlost() { up = city.live = false; now = first; canvas.remove(); host.classList.remove('up'); first.glideTo(last[0], { ...last[1], ms: 0 }); },
          });
          real.setLit(lit); await real.glideTo(last[0], { ...last[1], ms: 0 });
          now = real; up = city.live = true; real.render(); host.classList.add('up');
        } catch (e) { canvas.remove(); throw e; }
      },
    };
    return city;
  };
})();
