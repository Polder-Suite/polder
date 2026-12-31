/** Line based differences, and the small edits that the API takes. Pure functions. */
import type { Edit } from './data';

export interface Part {
  kind: 'same' | 'add' | 'remove';
  lines: string[];
}

/** Past this many changed lines, the middle is shown as replaced as a whole. */
const MAX_CHANGES = 2000;

/** Myers' algorithm: the shortest way from `a` to `b`. */
function middle(a: string[], b: string[]): Part['kind'][] | undefined {
  const max = Math.min(a.length + b.length, MAX_CHANGES);
  const offset = max + 1;
  const reach = new Int32Array(2 * max + 3);
  const trace: Int32Array[] = [];
  let found = -1;
  for (let d = 0; d <= max && found < 0; d++) {
    for (let k = -d; k <= d; k += 2) {
      let x = k === -d || (k !== d && reach[offset + k - 1]! < reach[offset + k + 1]!) ? reach[offset + k + 1]! : reach[offset + k - 1]! + 1;
      let y = x - k;
      while (x < a.length && y < b.length && a[x] === b[y]) {
        x++;
        y++;
      }
      reach[offset + k] = x;
      if (x >= a.length && y >= b.length) found = d;
    }
    // Only the part that was written, so that the memory grows with the changes.
    trace.push(reach.slice(offset - d, offset + d + 1));
  }
  if (found < 0) return undefined;

  const steps: Part['kind'][] = [];
  let x = a.length;
  let y = b.length;
  for (let d = found; d > 0; d--) {
    const before = trace[d - 1]!;
    const at = (k: number) => before[k + d - 1] ?? 0;
    const k = x - y;
    const down = k === -d || (k !== d && at(k - 1) < at(k + 1));
    const previousK = down ? k + 1 : k - 1;
    const previousX = at(previousK);
    const previousY = previousX - previousK;
    while (x > previousX && y > previousY && a[x - 1] === b[y - 1]) {
      steps.push('same');
      x--;
      y--;
    }
    steps.push(down ? 'add' : 'remove');
    x = previousX;
    y = previousY;
  }
  while (x > 0 && y > 0) {
    steps.push('same');
    x--;
    y--;
  }
  return steps.reverse();
}

function compare(a: string[], b: string[]): Part[] {
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let end = 0;
  while (end < a.length - start && end < b.length - start && a[a.length - 1 - end] === b[b.length - 1 - end]) end++;
  const left = a.slice(start, a.length - end);
  const right = b.slice(start, b.length - end);
  const steps = middle(left, right) ?? [
    ...left.map(() => 'remove' as const),
    ...right.map(() => 'add' as const),
  ];

  const parts: Part[] = [];
  const push = (kind: Part['kind'], line: string) => {
    const last = parts[parts.length - 1];
    if (last?.kind === kind) last.lines.push(line);
    else parts.push({ kind, lines: [line] });
  };
  a.slice(0, start).forEach((line) => push('same', line));
  let x = 0;
  let y = 0;
  for (const step of steps) {
    if (step === 'same') {
      push('same', left[x]!);
      x++;
      y++;
    } else if (step === 'remove') push('remove', left[x++]!);
    else push('add', right[y++]!);
  }
  a.slice(a.length - end).forEach((line) => push('same', line));
  return parts;
}

const split = (text: string) => (text === '' ? [] : text.split('\n'));

export const diffLines = (before: string, after: string): Part[] => compare(split(before), split(after));

/** The same rule as the server: every `find` occurs exactly once. */
export function applyEdits(text: string, edits: Edit[]): string | null {
  let result = text;
  for (const { find, replace } of edits) {
    if (find === '') {
      if (result !== '') return null;
      result = replace;
      continue;
    }
    const at = result.indexOf(find);
    if (at < 0 || result.indexOf(find, at + 1) >= 0) return null;
    result = result.slice(0, at) + replace + result.slice(at + find.length);
  }
  return result;
}

const MAX_EDITS = 50;

/**
 * Edits that turn `before` into `after`, as small as they can be while every
 * `find` still occurs once. When that does not work out, the whole old text is
 * the `find`.
 */
export function smallEdits(before: string, after: string): Edit[] {
  if (before === after) return [];
  const whole = [{ find: before, replace: after }];
  // Lines keep their line break, so that joining them gives the text again.
  const lines = (text: string) => text.match(/[^\n]*\n|[^\n]+$/g) ?? [];
  const old = lines(before);

  interface Hunk {
    from: number;
    to: number;
    added: string;
  }
  const hunks: Hunk[] = [];
  let at = 0;
  let open: Hunk | undefined;
  for (const part of compare(old, lines(after))) {
    if (part.kind === 'same') {
      at += part.lines.length;
      open = undefined;
      continue;
    }
    if (!open) hunks.push((open = { from: at, to: at, added: '' }));
    if (part.kind === 'add') open.added += part.lines.join('');
    else {
      at += part.lines.length;
      open.to = at;
    }
  }
  if (hunks.length > MAX_EDITS || old.length === 0) return whole;

  // Takes lines around each change until the find occurs once.
  const ranges: { from: number; to: number }[] = [];
  for (const hunk of hunks) {
    let { from, to } = hunk;
    let tries = 0;
    for (;;) {
      const find = old.slice(from, to).join('');
      const first = find ? before.indexOf(find) : -1;
      if (first >= 0 && before.indexOf(find, first + 1) < 0) break;
      if (++tries > 20 || (from === 0 && to === old.length)) return whole;
      from = Math.max(0, from - 1);
      to = Math.min(old.length, to + 1);
    }
    const last = ranges[ranges.length - 1];
    if (last && from < last.to) {
      last.from = Math.min(last.from, from);
      last.to = Math.max(last.to, to);
    } else ranges.push({ from, to });
  }

  let next = 0;
  const edits = ranges.map(({ from, to }) => {
    let replace = '';
    let line = from;
    while (next < hunks.length && hunks[next]!.from >= from && hunks[next]!.to <= to) {
      const hunk = hunks[next++]!;
      replace += old.slice(line, hunk.from).join('') + hunk.added;
      line = hunk.to;
    }
    return { find: old.slice(from, to).join(''), replace: replace + old.slice(line, to).join('') };
  });
  return applyEdits(before, edits) === after ? edits : whole;
}

/** Puts what changed from `base` to `mine` into `theirs`, if both fit. */
export function combine(base: string, mine: string, theirs: string): string | null {
  return applyEdits(theirs, smallEdits(base, mine));
}
