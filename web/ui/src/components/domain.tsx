import { Link } from '../router';
import { Avatar, StatusTag, type Tone } from './display';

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
