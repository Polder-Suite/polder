/** Small things that several screens share. */
import { useEffect, useRef, useState, type ReactNode } from 'react';
import {
  api,
  ApiError,
  Banner,
  formatDateTime,
  newIdempotencyKey,
  StatusTag,
  usePeople,
  useData,
  useSession,
  useSharedData,
  type Person,
  type Tone,
} from '@polder/ui';
import type { IncidentStatus, Schedule, Severity } from './model';

/** Names for person keys. A key without a known person is shown as it is. */
export function useNames() {
  const people = usePeople(useSession().can('people:read')).data ?? [];
  const names = new Map(people.map((person) => [person.key, person.name]));
  return { people, name: (key: string) => names.get(key) ?? key };
}

/** Those who can be put in a rota or policy of a workspace: its members and organisation admins. */
export function useMembers(workspace: string | null | undefined): Person[] {
  const path = workspace ? `/v1/people?workspace=${encodeURIComponent(workspace)}` : '/v1/people';
  const found = useData(useSession().can('people:read') ? path : null, (signal) =>
    api.all<Person>(path, { signal }),
  );
  return (found.data ?? []).filter((person) => !person.deleted);
}

/** Says who is in a rota or policy and has left its workspace. */
export function NotMembers({ keys }: { keys: string[] | undefined }) {
  const { name } = useNames();
  if (!keys?.length) return null;
  return (
    <Banner tone="warning" title={`Not a member of this workspace anymore: ${keys.map(name).join(', ')}.`}>
      They are still paged when it is their turn. Take them out, or add them to the workspace again in Polder Hub.
    </Banner>
  );
}

/** Every schedule and who is on call, for the menu and for the pages. */
export function useSchedules() {
  const allowed = useSession().can('schedules:read');
  return useSharedData(
    allowed ? '/v1/schedules' : null,
    (signal) => api.all<Schedule>('/v1/schedules', { signal }),
    { pollMs: 60_000 },
  );
}

export function SeverityTag({ severity }: { severity: Severity }) {
  const tone = severity === 1 ? 'danger' : severity === 2 ? 'warning' : 'neutral';
  return <StatusTag tone={tone}>SEV {severity}</StatusTag>;
}

export function DeliveryNotice() {
  return (
    <p className="oc-notice">
      On-call does not send push messages, texts or calls yet. Pages are queued and shown here only.
    </p>
  );
}

/** `formatDateTime` for the middle of a sentence: `today 14:02` or `Fri 8 Jan 09:00`. */
export function when(value: string): string {
  return formatDateTime(value).replace(/^(Today|Yesterday|Tomorrow)/, (day) => day.toLowerCase());
}

/** Read aloud when `children` changes. */
export function Announce({ children }: { children: ReactNode }) {
  return (
    <p className="pl-hidden" role="status">
      {children}
    </p>
  );
}

/** The time, again every second. */
export function useNow(): Date {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const timer = setInterval(() => setNow(new Date()), 1000);
    return () => clearInterval(timer);
  }, []);
  return now;
}

export const STATUS_WORDS: Record<IncidentStatus, string> = {
  investigating: 'Investigating',
  fixing: 'Fixing',
  monitoring: 'Monitoring',
  resolved: 'Resolved',
};

const STATUS_TONES: Record<IncidentStatus, Tone> = {
  investigating: 'danger',
  fixing: 'warning',
  monitoring: 'progress',
  resolved: 'success',
};

export function IncidentStatusTag({ status }: { status: IncidentStatus }) {
  return <StatusTag tone={STATUS_TONES[status]}>{STATUS_WORDS[status]}</StatusTag>;
}

/**
 * The `Idempotency-Key` for what a form sends: the same again after a lost answer
 * does it once. A refusal is stored with its key, so after one the next try gets
 * a new key.
 */
export function useAttempt() {
  const attempt = useRef({ body: '', key: '' });
  function done() {
    attempt.current = { body: '', key: '' };
  }
  return {
    key(body: unknown): string {
      const text = JSON.stringify(body);
      if (attempt.current.body !== text) attempt.current = { body: text, key: newIdempotencyKey() };
      return attempt.current.key;
    },
    done,
    failed(error: unknown) {
      if (error instanceof ApiError && error.status >= 400 && error.status < 500) done();
    },
  };
}
