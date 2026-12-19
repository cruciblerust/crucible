// Deep equality as Vitest's `toEqual` and `toStrictEqual` read it.
//
// toEqual: an own key whose value is undefined counts as absent, and the
// prototype is not compared. toStrictEqual: both are, and sparse holes differ
// from undefined. Both: Object.is for primitives (so NaN equals NaN, and
// +0 and -0 differ only under strict), Date by time, RegExp by source and
// flags, Map and Set by content, typed arrays and ArrayBuffers by bytes,
// Error by name and message, cycles followed pairwise.

/** @param {unknown} a @param {unknown} b @param {boolean} strict */
export function equals(a, b, strict = false) {
  return eq(a, b, strict, new Map());
}

function eq(a, b, strict, seen) {
  if (Object.is(a, b)) return true;
  if (!strict && a === 0 && b === 0) return true;
  if (typeof a !== 'object' || typeof b !== 'object' || a === null || b === null) return false;

  // A pair under comparison already: assume equal, as a cycle repeats it.
  const pairs = seen.get(a);
  if (pairs?.has(b)) return true;
  if (pairs) pairs.add(b);
  else seen.set(a, new Set([b]));

  const tagA = Object.prototype.toString.call(a);
  if (tagA !== Object.prototype.toString.call(b)) return false;
  if (strict && Object.getPrototypeOf(a) !== Object.getPrototypeOf(b)) return false;

  switch (tagA) {
    case '[object Date]':
      return Object.is(a.getTime(), b.getTime());
    case '[object RegExp]':
      return a.source === b.source && a.flags === b.flags;
    case '[object Error]':
      return a.name === b.name && a.message === b.message;
    case '[object Number]':
    case '[object String]':
    case '[object Boolean]':
      return Object.is(a.valueOf(), b.valueOf());
    case '[object Map]': {
      if (a.size !== b.size) return false;
      for (const [k, v] of a) {
        if (!b.has(k) || !eq(v, b.get(k), strict, seen)) return false;
      }
      return true;
    }
    case '[object Set]': {
      if (a.size !== b.size) return false;
      outer: for (const v of a) {
        if (b.has(v)) continue;
        for (const w of b) if (eq(v, w, strict, seen)) continue outer;
        return false;
      }
      return true;
    }
    case '[object ArrayBuffer]':
      return bytes(new Uint8Array(a), new Uint8Array(b));
  }
  if (ArrayBuffer.isView(a)) {
    return a.constructor === b.constructor && bytes(new Uint8Array(a.buffer, a.byteOffset, a.byteLength), new Uint8Array(b.buffer, b.byteOffset, b.byteLength));
  }

  if (Array.isArray(a)) {
    if (a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) {
      if (strict && (i in a) !== (i in b)) return false;
      if (!eq(a[i], b[i], strict, seen)) return false;
    }
    return true;
  }

  const keysA = keys(a, strict);
  const keysB = keys(b, strict);
  if (keysA.length !== keysB.length) return false;
  for (const k of keysA) {
    if (!Object.hasOwn(b, k) && !(k in b)) return false;
    if (!eq(a[k], b[k], strict, seen)) return false;
  }
  return true;
}

function keys(o, strict) {
  const all = [...Object.keys(o), ...Object.getOwnPropertySymbols(o).filter((s) => Object.prototype.propertyIsEnumerable.call(o, s))];
  return strict ? all : all.filter((k) => o[k] !== undefined);
}

function bytes(x, y) {
  if (x.length !== y.length) return false;
  for (let i = 0; i < x.length; i++) if (x[i] !== y[i]) return false;
  return true;
}
