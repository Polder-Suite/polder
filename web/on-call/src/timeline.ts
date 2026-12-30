/** The timeline of an alert in plain sentences. */
import type { Entry, Method } from './model';

const METHOD_WORDS: Record<Method, string> = { push: 'push', sms: 'text', call: 'call' };

export function sentence(entry: Entry, name: (key: string) => string): string {
  const { kind, details } = entry;
  const person = entry.person ? name(entry.person) : null;
  const actor = person ? (details.actor === 'agent' ? `An agent for ${person}` : person) : 'Someone';
  switch (kind) {
    case 'triggered':
      return 'The alert came in.';
    case 'page_queued': {
      // Nothing is delivered yet, so this must not say that someone was paged.
      const how = (details.notify ?? []).map((method) => METHOD_WORDS[method] ?? method).join(' and ');
      const about = [details.step && `step ${details.step}`, how].filter(Boolean).join(', ');
      return `A page for ${person ?? 'someone'} is queued${about ? ` (${about})` : ''}. Nothing has been sent.`;
    }
    case 'nobody_on_call':
      return `Step ${details.step} reached nobody, because nobody was on call in the schedule.`;
    case 'acknowledged':
      return `${actor} acknowledged. Nobody else is paged.`;
    case 'escalated':
      return `${actor} asked to page the next person now.`;
    case 'resolved':
      if (person) return `${actor} resolved the alert.`;
      return details.event ? 'The monitoring tool reported that this is fixed.' : 'The alert was resolved.';
    default:
      return `Recorded: ${kind.replaceAll('_', ' ')}.`;
  }
}
