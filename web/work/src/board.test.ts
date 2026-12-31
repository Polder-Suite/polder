import { describe, expect, it } from 'vitest';
import { applyMove, targetAt } from './board';
import { historySentence } from './history';
import { suggestProjectKey } from './components/ProjectForm';
import { board, item } from './testing';

const order = (value: ReturnType<typeof board>) =>
  value.columns.map((column) => [column.total, ...column.items.map((card) => card.key)]);

describe('Moving cards', () => {
  const start = board([[item(1), item(2), item(3)], [item(4)]]);

  it('names the place by the card next to it', () => {
    const others = [{ key: 'PAY-1' }, { key: 'PAY-2' }];
    expect(targetAt('s', others, 0)).toEqual({ status: 's', before: 'PAY-1' });
    expect(targetAt('s', others, 1)).toEqual({ status: 's', after: 'PAY-1' });
    expect(targetAt('s', others, 2)).toEqual({ status: 's', after: 'PAY-2' });
    expect(targetAt('s', [], 0)).toEqual({ status: 's', position: 'last' });
  });

  it('moves within and between columns and keeps the counts', () => {
    const within = applyMove(start, 'PAY-3', { status: 'sts_todo', before: 'PAY-1' });
    expect(order(within)[0]).toEqual([3, 'PAY-3', 'PAY-1', 'PAY-2']);
    const across = applyMove(start, 'PAY-1', { status: 'sts_doing', after: 'PAY-4' });
    expect(order(across).slice(0, 2)).toEqual([
      [2, 'PAY-2', 'PAY-3'],
      [2, 'PAY-4', 'PAY-1'],
    ]);
    expect(across.columns[1]!.items[1]!.status).toBe('In progress');
    expect(applyMove(start, 'PAY-9', { status: 'sts_done' })).toBe(start);
  });
});

describe('History sentences', () => {
  const names = { person: (key: string) => ({ eva: 'Eva' })[key] ?? key, cycle: () => 'Sprint 24' };
  const entry = { at: '2027-01-04T10:00:00Z', person: 'eva', actor: 'person', kind: 'moved' } as const;

  it('says who moved what, also for an agent', () => {
    const changes = { status: { from: 'To do', to: 'In progress' }, position: { from: 1, to: 2 } };
    expect(historySentence({ ...entry, changes }, names)).toBe('Eva moved this from To do to In progress.');
    expect(historySentence({ ...entry, actor: 'agent', changes }, names)).toBe(
      'An agent for Eva moved this from To do to In progress.',
    );
    expect(historySentence({ ...entry, changes: { position: { from: 3, to: 1 } } }, names)).toBe(
      'Eva moved this from place 3 to place 1 in its column.',
    );
  });

  it('puts several changes in one sentence', () => {
    const changes = {
      priority: { from: 'medium', to: 'high' },
      assignee: { from: null, to: 'eva' },
      cycle: { from: null, to: 'cyc_24' },
    };
    expect(historySentence({ ...entry, kind: 'changed', changes }, names)).toBe(
      'Eva changed the priority from Medium to High, assigned this to Eva and put this in Sprint 24.',
    );
  });
});

describe('A suggested project key', () => {
  it('uses the first letters', () => {
    expect(suggestProjectKey('Payments')).toBe('PAY');
    expect(suggestProjectKey('Web shop team')).toBe('WST');
    expect(suggestProjectKey('  2024 platform')).toBe('P');
  });
});
