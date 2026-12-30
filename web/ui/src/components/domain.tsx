import { Link } from '../router';
import { Button } from './Button';
import { Avatar, StatusTag, type Tone } from './display';

export interface AlertRowProps {
  severity: 1 | 2 | 3;
  title: string;
  service: string;
  /** Already formatted, for example with `formatDateTime`. */
  time: string;
  /** Makes the title a link. */
  href?: string;
  acknowledgedBy?: string;
  resolved?: boolean;
  /** Without it, there is no Acknowledge button. */
  onAcknowledge?: () => void;
  busy?: boolean;
}

export function AlertRow(props: AlertRowProps) {
  const { severity, title, service, time, href, acknowledgedBy, resolved, onAcknowledge, busy } = props;
  return (
    <div className="pl-alert">
      <StatusTag tone={severity === 1 ? 'danger' : severity === 2 ? 'warning' : 'neutral'}>
        SEV {severity}
      </StatusTag>
      <div className="pl-alert__main">
        <strong>{href ? <Link href={href}>{title}</Link> : title}</strong>
        <span>
          {service} · {time}
        </span>
      </div>
      {resolved ? (
        <StatusTag tone="success">Resolved</StatusTag>
      ) : acknowledgedBy ? (
        <StatusTag tone="progress">Acknowledged by {acknowledgedBy}</StatusTag>
      ) : (
        onAcknowledge && (
          <Button variant="secondary" onClick={onAcknowledge} busy={busy}>
            Acknowledge
          </Button>
        )
      )}
    </div>
  );
}

export interface ServiceTileProps {
  name: string;
  owner: string;
  onCall?: string;
  dependsOn?: string[];
  status?: string;
  tone?: Tone;
  href?: string;
}

export function ServiceTile({ name, owner, onCall, dependsOn, status, tone = 'neutral', href }: ServiceTileProps) {
  return (
    <article className="pl-service">
      <header>
        <Avatar name={name} kind="thing" size={36} decorative />
        <div>{href ? <Link href={href}>{name}</Link> : name}</div>
        {status && <StatusTag tone={tone}>{status}</StatusTag>}
      </header>
      <dl>
        <dt>Owner</dt>
        <dd>{owner}</dd>
        {onCall !== undefined && (
          <>
            <dt>On call</dt>
            <dd>{onCall}</dd>
          </>
        )}
        {dependsOn && (
          <>
            <dt>Depends on</dt>
            <dd>{dependsOn.join(', ') || 'Nothing'}</dd>
          </>
        )}
      </dl>
    </article>
  );
}

export interface Shift {
  /** `null` when nobody is on call. */
  person: string | null;
  /** How many of the days it covers. */
  days: number;
  now?: boolean;
  color?: 'violet' | 'orange';
}

export interface OnCallScheduleProps {
  /** Heading of the first column. */
  label?: string;
  days: string[];
  rows: { name: string; shifts: Shift[] }[];
}

export function OnCallSchedule({ label = 'Schedule', days, rows }: OnCallScheduleProps) {
  return (
    <div className="pl-scroll" tabIndex={0} role="group" aria-label={label}>
      <table className="pl-sched">
        <thead>
          <tr>
            <th scope="col">{label}</th>
            {days.map((day) => (
              <th key={day} scope="col">
                {day}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={row.name}>
              <th scope="row">{row.name}</th>
              {row.shifts.map((shift, index) => {
                const look = shift.person === null ? 'gap' : shift.now ? 'now' : shift.color;
                return (
                  <td key={index} colSpan={shift.days}>
                    <span className={look ? `pl-shift pl-shift--${look}` : 'pl-shift'}>
                      {shift.person ?? 'Nobody'}
                      {shift.now && ', now'}
                    </span>
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
