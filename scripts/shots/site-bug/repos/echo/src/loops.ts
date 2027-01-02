export function save(loop: Loop) {
  store.put({ ...loop, tempo: loop.tempo ?? DEFAULT_TEMPO });
}
