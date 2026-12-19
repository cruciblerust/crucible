// The event stream: one JSON object per line, the envelope the rules name
// first (ver, event, ts, seq), then the event's own fields. The rules come
// from the rules.json crucible itself is built with, so the JavaScript side
// writes the stream the PHP side writes (crates/php/runner/src/Events.php).
import { writeSync } from 'node:fs';

export class Events {
  #seq = 0;
  #version;
  #names;
  #envelope;
  #fd;

  /** @param {number} fd where the lines go, stdout's descriptor @param {any} rules rules.json, decoded */
  constructor(fd, rules) {
    this.#fd = fd;
    this.#version = rules.events.version;
    this.#names = rules.events.names;
    this.#envelope = rules.events.envelope;
  }

  /** @param {string} event @param {Record<string, unknown>} payload */
  emit(event, payload = {}) {
    if (!this.#names.includes(event)) throw new Error(`\`${event}\` is no event the rules name`);
    for (const field of this.#envelope) {
      if (Object.hasOwn(payload, field)) throw new Error(`\`${field}\` is an envelope field, not a payload one`);
    }
    this.#seq++;
    // PHP writes microseconds and an offset: 2026-12-18T15:48:00.123000+00:00.
    const ts = new Date().toISOString().replace('Z', '000+00:00');
    const line = { ver: this.#version, event, ts, seq: this.#seq, ...payload };
    // Written at once, so a test that ends the process early still leaves its lines.
    writeSync(this.#fd, `${JSON.stringify(line)}\n`);
  }
}
