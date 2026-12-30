import { formatDateTime, viewerTimeZone } from '../time';

/** A moment in the viewer's zone. The tooltip names the zone. */
export function Time({ value }: { value: string }) {
  return (
    <time dateTime={value} title={`${new Date(value).toLocaleString('en-GB')} (${viewerTimeZone()})`}>
      {formatDateTime(value)}
    </time>
  );
}
