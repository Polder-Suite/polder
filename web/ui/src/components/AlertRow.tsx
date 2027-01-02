import type { ReactNode } from 'react';
import { Button } from './Button';
import { StatusTag } from './display';
import { Row } from './Rows';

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

/** A `Row` in `Rows`. */
export function AlertRow(props: AlertRowProps) {
  const { severity, title, service, time, href, acknowledgedBy, resolved, onAcknowledge, busy } = props;
  return (
    <Row
      lead={
        <StatusTag tone={severity === 1 ? 'danger' : severity === 2 ? 'warning' : 'neutral'}>SEV {severity}</StatusTag>
      }
      title={title}
      href={href}
      about={
        <>
          {service} · {time}
        </>
      }
      side={
        resolved ? (
          <StatusTag tone="success">Resolved</StatusTag>
        ) : acknowledgedBy ? (
          <StatusTag tone="progress">Acknowledged by {acknowledgedBy}</StatusTag>
        ) : (
          onAcknowledge && (
            <Button variant="secondary" onClick={onAcknowledge} busy={busy}>
              Acknowledge<span className="pl-hidden"> {title}</span>
            </Button>
          )
        )
      }
    />
  );
}
