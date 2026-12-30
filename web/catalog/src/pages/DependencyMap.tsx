/** The direct neighbours as a picture: what uses it, the service, what it needs. */
import { Link } from '@polder/ui';
import { serviceHref, type Affected } from '../data';

// These match `.cat-map` in app.css, so that the lines end in the middle of the boxes.
const BOX = 56;
const GAP = 12;
const SHOWN = 8;

const height = (count: number) => (count ? count * BOX + (count - 1) * GAP : BOX);

function Lines({ count, total, flip }: { count: number; total: number; flip?: boolean }) {
  const top = (total - height(count)) / 2;
  const middle = total / 2;
  return (
    <svg
      className="cat-map__lines"
      aria-hidden="true"
      height={total}
      viewBox={`0 0 100 ${total}`}
      preserveAspectRatio="none"
      fill="none"
    >
      {Array.from({ length: count }, (_, index) => {
        const y = top + index * (BOX + GAP) + BOX / 2;
        const [from, to] = flip ? [middle, y] : [y, middle];
        return <path key={index} d={`M0 ${from}C50 ${from} 50 ${to} 100 ${to}`} vectorEffect="non-scaling-stroke" />;
      })}
    </svg>
  );
}

function Side({ title, items, none }: { title: string; items: Affected[]; none: string }) {
  const shown = items.slice(0, SHOWN);
  return (
    <div className="cat-map__side">
      <h3>{title}</h3>
      {shown.length === 0 ? (
        <p className="cat-map__none">{none}</p>
      ) : (
        <ul>
          {shown.map((item) => (
            <li key={item.key}>
              <Link
                className={item.known_from === 'traffic' ? 'cat-map__box cat-map__box--traffic' : 'cat-map__box'}
                href={serviceHref(item.key)}
                title={item.key}
              >
                <span>{item.key}</span>
                {item.known_from === 'traffic' && <small>Seen in traffic</small>}
              </Link>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

export function DependencyMap({ service, up, down }: { service: string; up: Affected[]; down: Affected[] }) {
  const users = up.filter((item) => item.depth === 1);
  const needs = down.filter((item) => item.depth === 1);
  const left = Math.min(users.length, SHOWN);
  const right = Math.min(needs.length, SHOWN);
  const total = Math.max(height(left), height(right));
  const hidden = users.length - left + needs.length - right;
  return (
    <>
      <div className="cat-map" role="group" aria-label={`Direct neighbours of ${service}`}>
        <Side title="Used by" items={users} none="Nothing uses it" />
        <Lines count={left} total={total} />
        <div className="cat-map__side">
          <h3>This service</h3>
          <p className="cat-map__box cat-map__box--self" title={service}>
            <span>{service}</span>
          </p>
        </div>
        <Lines count={right} total={total} flip />
        <Side title="Needs" items={needs} none="It needs nothing" />
      </div>
      {hidden > 0 && <p className="pl-muted">{hidden} more are in the lists below.</p>}
    </>
  );
}
