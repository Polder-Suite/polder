import { describe, expect, it } from 'vitest';
import { applyEdits, combine, diffLines, smallEdits } from './diff';

describe('Differences', () => {
  it('sends only the lines that changed, with enough around them to be found once', () => {
    const before = 'a\nsame\nb\nsame\nc\n';
    const after = 'a\nsame\nb\nchanged\nc\n';
    const edits = smallEdits(before, after);
    expect(applyEdits(before, edits)).toBe(after);
    expect(edits).toHaveLength(1);
    expect(edits[0]!.find).not.toBe(before);
  });

  it('always gives edits that make the new text', () => {
    const words = ['', 'x', 'y', 'same', '## A'];
    let seed = 7;
    const random = (max: number) => (seed = (seed * 48271) % 2147483647) % max;
    const text = () => Array.from({ length: random(12) }, () => words[random(words.length)]).join('\n');
    for (let run = 0; run < 2000; run++) {
      const before = text();
      const after = text();
      expect(applyEdits(before, smallEdits(before, after)), JSON.stringify([before, after])).toBe(after);
      const parts = diffLines(before, after);
      const side = (skip: string) => parts.filter((part) => part.kind !== skip).flatMap((part) => part.lines).join('\n');
      expect([side('add'), side('remove')]).toEqual([before, after]);
    }
  });

  it('puts two changes together only when they do not touch', () => {
    const base = 'one\ntwo\nthree\nfour\nfive\n';
    expect(combine(base, base.replace('one', '1'), base.replace('five', '5'))).toBe('1\ntwo\nthree\nfour\n5\n');
    expect(combine(base, base.replace('two', 'mine'), base.replace('two', 'theirs'))).toBeNull();
  });
});
