import {
  Button,
  EmptyState,
  formatDateTime,
  Link,
  Loaded,
  navigate,
  PageHeader,
  Select,
  useSearch,
} from '@polder/ui';
import { serviceHref, useAllServices, usePaged, type Change } from '../data';
import { ChangeItem, LoadMore } from '../parts';

const PERIODS = [
  { value: '', label: 'Any time', ms: 0 },
  { value: 'hour', label: 'Last hour', ms: 3_600_000 },
  { value: 'day', label: 'Last day', ms: 86_400_000 },
  { value: 'week', label: 'Last week', ms: 7 * 86_400_000 },
];

function setFilter(name: string, value: string) {
  const search = new URLSearchParams(window.location.search);
  if (value) search.set(name, value);
  else search.delete(name);
  const query = search.toString();
  navigate(query ? `/changes?${query}` : '/changes', { replace: true });
}

/** Splits a list that is already newest first into days in the viewer's time zone. */
function byDay(changes: Change[]) {
  const days: { day: string; items: Change[] }[] = [];
  for (const change of changes) {
    const day = formatDateTime(change.at).replace(/ \d\d:\d\d$/, '');
    const last = days[days.length - 1];
    if (last?.day === day) last.items.push(change);
    else days.push({ day, items: [change] });
  }
  return days;
}

export function ChangesPage() {
  const search = useSearch();
  const service = search.get('service') ?? '';
  const period = PERIODS.find((option) => option.value === search.get('period')) ?? PERIODS[0]!;
  const services = useAllServices();
  const list = usePaged<Change>(`changes ${period.value} ${service}`, () => {
    const query = new URLSearchParams({ limit: '50' });
    if (service) query.set('service', service);
    if (period.ms) query.set('since', new Date(Date.now() - period.ms).toISOString());
    return `/v1/changes?${query}`;
  });
  const known = services.data ?? [];

  return (
    <>
      <PageHeader title="Changes">Releases and other changes across all services, newest first.</PageHeader>
      <div className="cat-filters">
        <Select label="Service" value={service} onChange={(event) => setFilter('service', event.target.value)}>
          <option value="">All services</option>
          {known.map((item) => (
            <option key={item.key} value={item.key}>
              {item.name}
            </option>
          ))}
          {service && !known.some((item) => item.key === service) && <option value={service}>{service}</option>}
        </Select>
        <Select label="Period" value={period.value} onChange={(event) => setFilter('period', event.target.value)}>
          {PERIODS.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </Select>
      </div>
      <Loaded data={list.first}>
        {(items) =>
          items.length === 0 ? (
            service || period.value ? (
              <EmptyState
                title="No changes match"
                action={
                  <Button variant="secondary" onClick={() => navigate('/changes', { replace: true })}>
                    Clear the filters
                  </Button>
                }
              >
                Try another service or a longer period.
              </EmptyState>
            ) : (
              <EmptyState title="There are no changes yet">
                Record one on the page of a service, or let your release pipeline send them.
              </EmptyState>
            )
          ) : (
            <>
              {byDay(items).map(({ day, items: changes }) => (
                <section key={day}>
                  <h2 className="subheading">{day}</h2>
                  <ul className="cat-changes">
                    {changes.map((change) => (
                      <ChangeItem key={change.id} change={change}>
                        <Link className="code cat-wrap" href={serviceHref(change.service)}>
                          {change.service}
                        </Link>
                      </ChangeItem>
                    ))}
                  </ul>
                </section>
              ))}
              <LoadMore list={list} />
            </>
          )
        }
      </Loaded>
    </>
  );
}
