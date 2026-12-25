// The app's own code city, live on a canvas: `city-wasm/` built from the app's renderer.
// Same interface as `createCity`; rejects where there is no WebGL2 (the page then shows its still).
(() => {
  const bytes = (text) => Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
  const unzip = (text) => new Response(new Blob([bytes(text)]).stream().pipeThrough(new DecompressionStream('gzip')));
  const load = async () => {
    const [wasm, data] = await Promise.all([unzip(CITY_WASM).arrayBuffer(), unzip(CITY_DATA).text()]);
    await wasm_bindgen({ module_or_path: wasm });
    return data;
  };

  // `onlost()`: the browser took the GPU back (a phone's sleeping tab); show the still.
  // `onframe(city)`: after each picture, to place what is drawn over it.
  window.createLiveCity = async (canvas, { onframe, onlost } = {}) => {
    const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
    const text = await load();
    const city = new wasm_bindgen.City(canvas, text);
    let [w, h, asked, flight] = [0, 0, 0, null];
    // Off screen or lost it draws nothing. `ratio`: pixels a point, lowered where flights are slow.
    let [seen, lost, slow, last] = [true, false, 0, 0];
    let ratio = Math.min(devicePixelRatio || 1, 2);

    const frame = (now) => {
      asked = 0;
      if (!w || lost) return;
      if (last && flight) pace(now - last);
      last = flight ? now : 0;
      let arrived;
      if (flight) {
        flight.from ||= now;
        const t = flight.ms ? Math.min(1, (now - flight.from) / flight.ms) : 1;
        city.fly(t);
        if (t === 1) { arrived = flight.done; flight = null; }
      }
      const again = city.render(now, calm);
      onframe?.(api);
      arrived?.(true);
      if (again || flight) ask();
    };
    const ask = () => {
      if (seen && !lost) asked ||= requestAnimationFrame(frame);
      else if (flight) { const was = flight; flight = null; if (!lost) city.fly(1); was.done(true); }
    };
    // Twelve more slow frames (under 40 a second) than quick ones: half a pixel less each way.
    const pace = (ms) => {
      slow = Math.max(0, slow + (ms > 25 ? 1 : -1));
      if (slow > 12 && ratio > 1) { slow = 0; ratio = Math.max(1, ratio - 0.5); api.resize(); }
    };
    const cut = () => { const was = flight; flight = null; was?.done(false); };
    const share = (x, y) => [x / w, y / h];

    const api = {
      resize() {
        const [cw, ch] = [canvas.clientWidth, canvas.clientHeight];
        if (!cw || !ch) return;
        const [pw, ph] = [Math.round(cw * ratio), Math.round(ch * ratio)];
        [w, h] = [cw, ch];
        if (canvas.width !== pw) canvas.width = pw;
        if (canvas.height !== ph) canvas.height = ph;
        city.resize(pw, ph, ratio);
        ask();
      },
      setView(v) {
        cut();
        city.set_view(v.yaw, v.pitch, v.zoom, v.pan[0], v.pan[1], v.lift, v.elevation);
        ask();
      },
      orbit(yaw, pitch) { cut(); city.orbit(yaw, pitch); ask(); },
      zoom(factor, x = w / 2, y = h / 2) { cut(); city.zoom(factor, ...share(x, y)); ask(); },
      // To a file's building or a folder; null: the whole city. True on arrival, false if cut short.
      glideTo(path, { ms = 1400, zoom = 0.3, yaw = 34, pitch = 38 } = {}) {
        cut();
        if (!city.aim(path ?? '', zoom, yaw, pitch)) return Promise.resolve(false);
        return new Promise((done) => { flight = { from: 0, ms: calm ? 0 : ms, done }; ask(); });
      },
      setLit(lit) {
        city.light(lit.map((l) => l.path), new Uint32Array(lit.map((l) => parseInt(l.colour.slice(1), 16))));
        ask();
      },
      project(path) { const [x, y, seen] = city.project(path); return { x: x * w, y: y * h, visible: seen === 1 }; },
      pick(x, y) { return city.pick(...share(x, y)) ?? null; },
      render: ask,
    };
    canvas.addEventListener('webglcontextlost', () => { lost = true; ask(); onlost?.(); });
    new IntersectionObserver(([e]) => { seen = e.isIntersecting; ask(); }).observe(canvas);
    new ResizeObserver(() => api.resize()).observe(canvas);
    api.resize();
    return api;
  };
})();
