/** The timeline of an incident in plain sentences. */
import { STATUS_WORDS } from './common';
import type { Entry, IncidentEntry } from './model';
import { sentence } from './timeline';

export function incidentSentence(entry: IncidentEntry, name: (key: string) => string): string {
  if (entry.source === 'alert') return sentence(entry as Entry, name);
  const { kind, details } = entry;
  const person = entry.person ? name(entry.person) : 'Someone';
  const actor = entry.actor === 'agent' ? `An agent for ${person}` : person;
  switch (kind) {
    case 'declared':
      return `${actor} declared this incident as SEV ${details.severity}.`;
    case 'update': {
      // There is no status page, so this must not say that customers can read it.
      const what = details.audience === 'public' ? 'a public update (published nowhere)' : 'an update';
      const moved = details.status ? ` and set the status to ${STATUS_WORDS[details.status]}` : '';
      return `${actor} wrote ${what}${moved}.`;
    }
    case 'role':
      return details.person
        ? `${actor} made ${name(details.person)} the ${details.role}.`
        : `${actor} left the role of ${details.role} empty.`;
    case 'follow_up':
      return `${actor} added a follow-up.`;
    case 'follow_up_done':
      return `${actor} ticked off a follow-up.`;
    case 'follow_up_reopened':
      return `${actor} opened a follow-up again.`;
    default:
      return `Recorded: ${kind.replaceAll('_', ' ')}.`;
  }
}
