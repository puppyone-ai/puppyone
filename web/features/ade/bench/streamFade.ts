// Spread a network burst over a few paint frames without withholding any
// bytes from Markdown or splitting a grapheme (including ZWJ emoji).
const graphemes = typeof Intl.Segmenter === 'function' ? new Intl.Segmenter() : undefined;

function sections(suffix: string) {
  const offsets = [0];
  if (graphemes && suffix.length >= 8 && suffix.length <= 256) {
    const ends = Array.from(graphemes.segment(suffix), s => s.index);
    const step = Math.max(4, Math.ceil(ends.length / 5));
    for (let i = step; i < ends.length; i += step) offsets.push(ends[i]);
  }
  offsets.push(suffix.length);
  return offsets;
}

// Static ranges don't split React-owned text nodes, move the selection or
// cause Markdown to be parsed again. Only track the newly appended suffix.
export function fadeAppends(root: HTMLElement) {
  if (typeof CSS === 'undefined' || !CSS.highlights || typeof Highlight === 'undefined' ||
    typeof StaticRange === 'undefined' || typeof MutationObserver === 'undefined') return () => {};
  type Piece = { range: StaticRange; born: number; key?: string };
  let pieces: Piece[] = [];
  let frame = 0;
  function remove(piece: Piece) {
    if (!piece.key) return;
    const group = CSS.highlights.get(piece.key);
    group?.delete(piece.range);
    if (!group?.size) CSS.highlights.delete(piece.key);
  }
  function tick() {
    const now = performance.now();
    pieces = pieces.filter(piece => {
      const age = now - piece.born;
      const end = piece.range.endContainer;
      if (age >= 220 || !end.isConnected || end.nodeType !== Node.TEXT_NODE ||
        piece.range.endOffset > (end as Text).length) {
        remove(piece);
        return false;
      }
      const key = 'po-append-' + Math.floor(Math.max(0, age) * 8 / 220);
      if (key !== piece.key) {
        remove(piece);
        piece.key = key;
        const group = CSS.highlights.get(key) ?? new Highlight();
        group.add(piece.range);
        if (!CSS.highlights.has(key)) CSS.highlights.set(key, group);
      }
      return true;
    });
    frame = pieces.length ? requestAnimationFrame(tick) : 0;
  }
  const observer = new MutationObserver(records => {
    if (document.hidden) return;
    const now = performance.now();
    for (const { target, oldValue } of records) {
      if (!(target instanceof Text) || !oldValue || target.length <= oldValue.length ||
        !target.data.startsWith(oldValue) || !target.isConnected) continue;
      const offsets = sections(target.data.slice(oldValue.length));
      for (let i = 1; i < offsets.length; i++) {
        const range = new StaticRange({ startContainer: target, endContainer: target,
          startOffset: oldValue.length + offsets[i - 1], endOffset: oldValue.length + offsets[i] });
        pieces.push({ range, born: now + (i - 1) * 20 });
      }
    }
    if (pieces.length) {
      cancelAnimationFrame(frame);
      tick();
    }
  });
  observer.observe(root, { subtree: true, characterData: true, characterDataOldValue: true });
  return () => {
    observer.disconnect();
    cancelAnimationFrame(frame);
    pieces.forEach(remove);
  };
}
