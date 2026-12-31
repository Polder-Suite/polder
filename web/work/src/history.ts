/** The history of an item in plain sentences. */
import { PRIORITY_WORDS, TYPE_WORDS, type HistoryEntry, type ItemType, type Priority } from './data';

export interface Names {
  person: (key: string) => string;
  cycle: (id: string) => string;
}

export function actorName(person: string | null, actor: HistoryEntry['actor'], name: (key: string) => string): string {
  if (actor === 'service') return 'a service';
  if (actor === 'agent') return person ? `an agent for ${name(person)}` : 'an agent';
  return person ? name(person) : 'someone';
}

export const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

const text = (value: unknown) => (typeof value === 'string' ? value : '');
const list = (value: unknown) => (Array.isArray(value) && value.length > 0 ? value.join(', ') : 'none');

function phrase(field: string, from: unknown, to: unknown, names: Names): string {
  switch (field) {
    case 'type':
      return `changed the type from ${TYPE_WORDS[from as ItemType] ?? text(from)} to ${TYPE_WORDS[to as ItemType] ?? text(to)}`;
    case 'title':
      return `changed the title from “${text(from)}” to “${text(to)}”`;
    case 'description':
      return to === null ? 'removed the description' : 'changed the description';
    case 'priority':
      return `changed the priority from ${PRIORITY_WORDS[from as Priority] ?? text(from)} to ${PRIORITY_WORDS[to as Priority] ?? text(to)}`;
    case 'assignee':
      return to === null ? `took ${names.person(text(from))} off this` : `assigned this to ${names.person(text(to))}`;
    case 'services':
      return `changed the services from ${list(from)} to ${list(to)}`;
    case 'cycle':
      if (to === null) return `moved this from ${names.cycle(text(from))} to the backlog`;
      if (from === null) return `put this in ${names.cycle(text(to))}`;
      return `moved this from ${names.cycle(text(from))} to ${names.cycle(text(to))}`;
    case 'status':
      return `moved this from ${text(from)} to ${text(to)}`;
    default:
      return `changed ${field}`;
  }
}

export function historySentence(entry: HistoryEntry, names: Names): string {
  const who = capital(actorName(entry.person, entry.actor, names.person));
  if (entry.kind === 'created') return `${who} created this.`;
  if (entry.kind === 'commented') return `${who} added a comment.`;
  if (entry.kind === 'deleted') return `${who} deleted this.`;
  const { status, position, ...rest } = entry.changes;
  if (entry.kind === 'moved' && !status && position) {
    return `${who} moved this from place ${String(position.from)} to place ${String(position.to)} in its column.`;
  }
  const parts = Object.entries(status ? { status, ...rest } : rest).map(([field, change]) =>
    phrase(field, change.from, change.to, names),
  );
  if (parts.length === 0) return `${who} changed this.`;
  const last = parts.pop()!;
  return `${who} ${parts.length ? `${parts.join(', ')} and ${last}` : last}.`;
}
