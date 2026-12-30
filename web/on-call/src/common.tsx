/** Small things that several screens share. */
import { useEffect, useState, type ReactNode } from 'react';
import { formatDateTime, StatusTag, usePeople } from '@polder/ui';
import type { Severity } from './model';

/** Names for person keys. A key without a known person is shown as it is. */
export function useNames() {
  const people = usePeople().data ?? [];
  const names = new Map(people.map((person) => [person.key, person.name]));
  return { people, name: (key: string) => names.get(key) ?? key };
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
