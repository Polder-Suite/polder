import type { ReactNode } from 'react';
import { Link } from '../router';
import { Button } from './Button';
import { StatusTag } from './display';

export interface AlertRowProps {
  /** 1 is the most serious. */
  severity: 1 | 2 | 3 | 4;
  title: string;
  /** The key, which can be a link. */
  service: ReactNode;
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
            Acknowledge<span className="pl-hidden"> {title}</span>
          </Button>
        )
      )}
    </div>
  );
}
