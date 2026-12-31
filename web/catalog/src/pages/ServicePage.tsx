import { useState } from 'react';
import {
  api,
  ApiError,
  Avatar,
  Banner,
  Button,
  Dialog,
  EmptyState,
  Link,
  LinkButton,
  Loaded,
  PageHeader,
  Time,
  useData,
  useProductUrl,
  useSession,
  type Page,
} from '@polder/ui';
import {
  serviceHref,
  servicePath,
  usePersonName,
  useTeams,
  type Affected,
  type Change,
  type ServiceDetail,
} from '../data';
import { ChangeItem } from '../parts';
import { DependencyMap } from './DependencyMap';
import { ChangeForm, DependenciesForm, EditServiceForm } from './ServiceForms';

export function ServicePage({ serviceKey }: { serviceKey: string }) {
  const path = servicePath(serviceKey);
  const changesPath = `/v1/changes?service=${encodeURIComponent(serviceKey)}&limit=5`;
  const { can } = useSession();
  const onCall = useProductUrl('on-call');
  const { teams, teamName } = useTeams();
  const service = useData(path, (signal) => api.getWithETag<ServiceDetail>(path, { signal }));
  const impact = useData(`${path}/impact`, async (signal) => {
    const get = (direction: string) =>
      api.get<{ items: Affected[] }>(`${path}/impact?direction=${direction}&depth=20`, { signal });
    const [up, down] = await Promise.all([get('up'), get('down')]);
    return { up: up.items, down: down.items };
  });
  const changes = useData(changesPath, (signal) => api.get<Page<Change>>(changesPath, { signal }));
  const [dialog, setDialog] = useState<'edit' | 'dependencies' | 'change' | null>(null);
  const close = () => setDialog(null);

  if (service.data === undefined) {
    if (service.error instanceof ApiError && service.error.status === 404) {
      return (
        <>
          <PageHeader title="Service not found" />
          <EmptyState
            title={`There is no service ${serviceKey}`}
            action={<LinkButton href="/">See all services</LinkButton>}
          />
        </>
      );
    }
    return (
      <>
        <PageHeader title={serviceKey} />
        <Loaded data={service}>{() => null}</Loaded>
      </>
    );
  }

  const found = service.data.data;
  return (
    <>
      <div className="cat-head">
        <Avatar name={found.name} kind="thing" size={56} decorative />
        <PageHeader
          title={found.name}
          actions={
            <div className="pl-row">
              {onCall && (
                <LinkButton variant="secondary" href={`${onCall}/?${new URLSearchParams({ service: found.key })}`}>
                  See alerts in On-call
                </LinkButton>
              )}
              {can('services:write') && (
                <Button variant="secondary" onClick={() => setDialog('edit')}>
                  Edit
                </Button>
              )}
            </div>
          }
        >
          {found.description ?? 'No description'}
        </PageHeader>
      </div>
      {found.missing && (
        <Banner tone="warning" title="Missing.">
          Every source that knew this service stopped seeing it. Check whether it still runs.
        </Banner>
      )}
      <Loaded data={service}>
        {() => (
          <div className="pl-columns">
            <div className="cat-sections">
              <section aria-labelledby="impact">
                <div className="cat-sectionhead">
                  <h2 id="impact" className="heading">
                    What breaks if this breaks
                  </h2>
                  {can('services:write') && (
                    <Button variant="secondary" icon="link" onClick={() => setDialog('dependencies')}>
                      Edit dependencies
                    </Button>
                  )}
                </div>
                <Loaded data={impact}>
                  {({ up, down }) => (
                    <div className="pl-stack">
                      <DependencyMap service={found.key} up={up} down={down} />
                      <ImpactList
                        title="Affected if it breaks"
                        items={up}
                        none="Nothing is known to use this service."
                        teamName={teamName}
                      />
                      <ImpactList
                        title="What it needs"
                        items={down}
                        none="It is not known to need anything."
                        teamName={teamName}
                      />
                    </div>
                  )}
                </Loaded>
              </section>
              <section aria-labelledby="changes">
                <div className="cat-sectionhead">
                  <h2 id="changes" className="heading">
                    Latest changes
                  </h2>
                  {can('changes:write') && (
                    <Button variant="secondary" icon="plus" onClick={() => setDialog('change')}>
                      Record a change
                    </Button>
                  )}
                </div>
                <Loaded data={changes}>
                  {({ items, next_cursor }) =>
                    items.length === 0 ? (
                      <p className="pl-muted">No changes recorded yet. Your release pipeline can send them.</p>
                    ) : (
                      <>
                        <ul className="cat-changes">
                          {items.map((change) => (
                            <ChangeItem key={change.id} change={change} />
                          ))}
                        </ul>
                        {next_cursor && (
                          <p>
                            <Link href={`/changes?service=${encodeURIComponent(found.key)}`}>
                              All changes of this service
                            </Link>
                          </p>
                        )}
                      </>
                    )
                  }
                </Loaded>
              </section>
            </div>
            <aside className="cat-sections">
              <Owner service={found} />
              <section className="cat-aside" aria-labelledby="about">
                <h2 id="about" className="subheading">
                  Where this comes from
                </h2>
                <p>
                  <span className="pl-muted">Key </span>
                  <span className="pl-key cat-wrap">{found.key}</span>
                </p>
                {found.sources.length === 0 ? (
                  <p>Added by hand. No source has reported it.</p>
                ) : (
                  <ul className="cat-plain">
                    {found.sources.map((source) => (
                      <li key={source.source}>
                        <strong className="cat-wrap">{source.source}</strong>
                        <br />
                        {source.missing ? 'No longer sees it. Last seen ' : 'Last seen '}
                        <Time value={source.seen_at} />
                      </li>
                    ))}
                  </ul>
                )}
              </section>
            </aside>
          </div>
        )}
      </Loaded>

      <Dialog open={dialog === 'edit'} title="Edit service" onClose={close}>
        <EditServiceForm
          service={found}
          etag={service.data.etag}
          teams={teams.data ?? []}
          teamName={teamName}
          onReload={service.refetch}
          onCancel={close}
          onSaved={() => {
            close();
            void service.refetch();
          }}
        />
      </Dialog>
      <Dialog open={dialog === 'dependencies'} title="Edit dependencies" onClose={close}>
        <DependenciesForm
          service={found}
          onCancel={close}
          onSaved={() => {
            close();
            void service.refetch();
            void impact.refetch();
          }}
        />
      </Dialog>
      <Dialog open={dialog === 'change'} title="Record a change" onClose={close}>
        <ChangeForm
          serviceKey={found.key}
          onCancel={close}
          onSaved={() => {
            close();
            void changes.refetch();
          }}
        />
      </Dialog>
    </>
  );
}

function ImpactList({
  title,
  items,
  none,
  teamName,
}: {
  title: string;
  items: Affected[];
  none: string;
  teamName: (key: string) => string;
}) {
  return (
    <div>
      <h3 className="subheading">{title}</h3>
      {items.length === 0 ? (
        <p className="pl-muted">{none}</p>
      ) : (
        <ul className="cat-impact">
          {items.map((item) => (
            <li key={item.key}>
              <Link className="code cat-wrap" href={serviceHref(item.key)}>
                {item.key}
              </Link>
              <span>{item.depth === 1 ? 'Direct' : `${item.depth} steps away`}</span>
              <span>{item.known_from === 'declared' ? 'Declared' : 'Seen in traffic'}</span>
              <span className="pl-muted">{item.owner ? teamName(item.owner) : 'No owner'}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function Owner({ service }: { service: ServiceDetail }) {
  const { teams, teamName } = useTeams();
  const { personName } = usePersonName();
  const team = teams.data?.find((other) => other.key === service.owner);
  return (
    <section className="cat-aside" aria-labelledby="owner">
      <h2 id="owner" className="subheading">
        Who to ask
      </h2>
      {service.owner === null ? (
        <p>This service has no owner yet.</p>
      ) : (
        <>
          <div className="pl-row">
            <Avatar name={teamName(service.owner)} kind="thing" decorative />
            <span>
              <strong className="cat-wrap">{teamName(service.owner)}</strong>
              <br />
              Owner
            </span>
          </div>
          {team &&
            (team.members.length === 0 ? (
              <p className="pl-muted">This team has no members.</p>
            ) : (
              <ul className="cat-plain" aria-label="Members">
                {team.members.map((key) => (
                  <li key={key} className="pl-row">
                    <Avatar name={personName(key)} decorative />
                    <span className="cat-wrap">{personName(key)}</span>
                  </li>
                ))}
              </ul>
            ))}
        </>
      )}
    </section>
  );
}
