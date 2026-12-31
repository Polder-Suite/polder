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
  navigate,
  PageHeader,
  StatusTag,
  Time,
  useData,
  useProductUrl,
  useSession,
  type Page,
  useOpenedWorkspace,
  useWorkspaces,
  ReadOnly,
  MoveWorkspace,
} from '@polder/ui';
import {
  itemHref,
  itemPath,
  KINDS,
  KNOWN_FROM,
  LIFECYCLES,
  RELATIONS,
  usePersonName,
  useTeams,
  webAddress,
  type Affected,
  type Change,
  type ItemDetail,
  type Related,
  type RelationType,
} from '../data';
import { ChangeItem } from '../parts';
import { DependencyMap } from './DependencyMap';
import { ChangeForm, DeleteForm, EditItemForm, RelationsForm } from './ItemForms';

export function ItemPage({ itemKey }: { itemKey: string }) {
  const path = itemPath(itemKey);
  const changesPath = `/v1/changes?service=${encodeURIComponent(itemKey)}&limit=5`;
  const { can } = useSession();
  const onCall = useProductUrl('on-call');
  const { teams, teamName } = useTeams();
  const item = useData(path, (signal) => api.getWithETag<ItemDetail>(path, { signal }));
  const impact = useData(`${path}/impact`, async (signal) => {
    const get = (direction: string) =>
      api.get<{ items: Affected[] }>(`${path}/impact?direction=${direction}&depth=20`, { signal });
    const [up, down] = await Promise.all([get('up'), get('down')]);
    return { up: up.items, down: down.items };
  });
  const changes = useData(changesPath, (signal) => api.get<Page<Change>>(changesPath, { signal }));
  const [dialog, setDialog] = useState<'edit' | 'relations' | 'change' | 'delete' | null>(null);
  const close = () => setDialog(null);
  const { carry, canChange } = useWorkspaces();
  useOpenedWorkspace(itemKey, item.data?.data.workspace);

  if (item.data === undefined) {
    if (item.error instanceof ApiError && item.error.status === 404) {
      return (
        <>
          <PageHeader title="Item not found" />
          <EmptyState
            title={`There is no item ${itemKey}`}
            action={<LinkButton href="/items">See all items</LinkButton>}
          />
        </>
      );
    }
    return (
      <>
        <PageHeader title={itemKey} />
        <Loaded data={item}>{() => null}</Loaded>
      </>
    );
  }

  const found = item.data.data;
  const retired = found.lifecycle === 'retired';
  const mine = canChange(found.workspace);
  const canWrite = can('services:write') && mine;
  const seenBy = found.sources.filter((source) => !source.missing).map((source) => source.source);
  return (
    <>
      <div className="cat-head">
        <Avatar name={found.name} kind="thing" size={56} decorative />
        <PageHeader
          title={found.name}
          actions={
            <div className="pl-row">
              {onCall && found.kind === 'service' && (
                <LinkButton variant="secondary" href={carry(`${onCall}/?${new URLSearchParams({ service: found.key })}`)}>
                  See alerts in On-call
                </LinkButton>
              )}
              {canWrite && (
                <Button variant="secondary" onClick={() => setDialog('edit')}>
                  Edit
                </Button>
              )}
              {canWrite && (
                <MoveWorkspace
                  what={found.name}
                  workspace={found.workspace}
                  along={movesAlong(found)}
                  onMove={async (to) => {
                    await api.put(itemPath(found.key), moveBody(found, to), { ifMatch: item.data!.etag ?? undefined });
                    await item.refetch();
                    void impact.refetch();
                  }}
                />
              )}
              {canWrite && retired && seenBy.length === 0 && (
                <Button variant="danger" onClick={() => setDialog('delete')}>
                  Delete
                </Button>
              )}
            </div>
          }
        >
          {found.description ?? 'No description'}
        </PageHeader>
      </div>
      <ReadOnly workspace={found.workspace} />
      {found.missing && (
        <Banner tone="warning" title="Missing.">
          Every source that knew this item stopped seeing it. Check whether it still exists.
        </Banner>
      )}
      {retired && seenBy.length > 0 && (
        <Banner tone="warning" title="Retired, but still seen.">
          Seen by {seenBy.join(', ')}. Remove it there, or change its lifecycle if it is still in use. It cannot be
          deleted while a source sees it.
        </Banner>
      )}
      <Loaded data={item}>
        {() => (
          <div className="pl-columns">
            <div className="cat-sections">
              <section aria-labelledby="relations">
                <div className="cat-sectionhead">
                  <h2 id="relations" className="heading">
                    Relations
                  </h2>
                  {canWrite && (
                    <Button variant="secondary" icon="link" onClick={() => setDialog('relations')}>
                      Edit relations
                    </Button>
                  )}
                </div>
                <Relations item={found} />
              </section>
              <section aria-labelledby="impact">
                <h2 id="impact" className="heading">
                  What breaks if this breaks
                </h2>
                {retired && <p className="pl-muted">This item is retired. Other impact views leave it out.</p>}
                <Loaded data={impact}>
                  {({ up, down }) => (
                    <div className="pl-stack">
                      <DependencyMap item={found.key} up={up} down={down} />
                      <ImpactList
                        title="Affected if it breaks"
                        items={up}
                        none="Nothing is known to be affected."
                        teamName={teamName}
                      />
                      <ImpactList
                        title="What it depends on"
                        items={down}
                        none="It is not known to depend on anything."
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
                  {can('changes:write') && mine && (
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
                              All changes of this item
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
              <Details item={found} />
              <Owner item={found} />
              <section className="cat-aside" aria-labelledby="about">
                <h2 id="about" className="subheading">
                  Where this comes from
                </h2>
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

      <Dialog open={dialog === 'edit'} title="Edit item" onClose={close}>
        <EditItemForm
          item={found}
          etag={item.data.etag}
          teams={teams.data ?? []}
          teamName={teamName}
          onReload={item.refetch}
          onCancel={close}
          onSaved={() => {
            close();
            void item.refetch();
            void impact.refetch();
          }}
        />
      </Dialog>
      <Dialog open={dialog === 'relations'} title="Edit relations" onClose={close}>
        <RelationsForm
          item={found}
          onCancel={close}
          onSaved={() => {
            close();
            void item.refetch();
            void impact.refetch();
          }}
        />
      </Dialog>
      <Dialog open={dialog === 'change'} title="Record a change" onClose={close}>
        <ChangeForm
          itemKey={found.key}
          onCancel={close}
          onSaved={() => {
            close();
            void changes.refetch();
          }}
        />
      </Dialog>
      <Dialog open={dialog === 'delete'} title="Delete item" onClose={close}>
        <DeleteForm item={found} etag={item.data.etag} onCancel={close} onDeleted={() => navigate('/items')} />
      </Dialog>
    </>
  );
}

/** What the dialog says about moving: relations stay within one workspace. */
function movesAlong(item: ItemDetail) {
  const related = [...new Set([...item.relations, ...item.incoming].map((relation) => relation.item))];
  return related.length === 0
    ? 'Its changes move along.'
    : `Its changes move along. Its relations are removed, with: ${related.join(', ')}.`;
}

/** A `PUT` replaces what was set by hand, so all of that goes along. */
function moveBody(item: ItemDetail, workspace: string) {
  const set = Object.fromEntries(Object.entries(item.set_by_hand).filter(([, value]) => value !== null));
  return { ...set, workspace };
}

/** How a relation is known, such as `Declared, seen in traffic by mesh`. */
function howKnown(relations: Related[]) {
  const texts = relations.map((relation) =>
    relation.source ? `${KNOWN_FROM[relation.known_from].replace(' by a source', '')} by ${relation.source}` : 'Declared',
  );
  return texts.map((text, index) => (index ? text.charAt(0).toLowerCase() + text.slice(1) : text)).join(', ');
}

/** Both directions, grouped by type. */
function Relations({ item }: { item: ItemDetail }) {
  const types = Object.keys(RELATIONS) as RelationType[];
  const groups = (['out', 'in'] as const).flatMap((side) =>
    types.map((type) => {
      const relations = (side === 'out' ? item.relations : item.incoming).filter((r) => r.type === type);
      const others = [...new Set(relations.map((r) => r.item))];
      return { title: RELATIONS[type][side], others, relations };
    }),
  );
  const shown = groups.filter((group) => group.others.length > 0);
  if (shown.length === 0) return <p className="pl-muted">It is not related to anything yet.</p>;
  return (
    <>
      {shown.map((group) => (
        <div key={group.title}>
          <h3 className="subheading">{group.title}</h3>
          <ul className="cat-plain" aria-label={group.title}>
            {group.others.map((other) => (
              <li key={other}>
                <Link className="code cat-wrap" href={itemHref(other)}>
                  {other}
                </Link>{' '}
                <span className="pl-muted">{howKnown(group.relations.filter((r) => r.item === other))}</span>
              </li>
            ))}
          </ul>
        </div>
      ))}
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
        <ul className="cat-impact" aria-label={title}>
          {items.map((item) => (
            <li key={item.key}>
              <span>
                <Link className="code cat-wrap" href={itemHref(item.key)}>
                  {item.key}
                </Link>{' '}
                <span className="pl-muted">{KINDS[item.kind]}</span>
              </span>
              <span>{item.depth === 1 ? 'Direct' : `${item.depth} steps away`}</span>
              <span>{KNOWN_FROM[item.known_from]}</span>
              <span className="pl-muted">{item.owner ? teamName(item.owner) : 'No owner'}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function Details({ item }: { item: ItemDetail }) {
  const properties = Object.entries(item.properties).sort(([a], [b]) => a.localeCompare(b));
  return (
    <section className="cat-aside" aria-labelledby="details">
      <h2 id="details" className="subheading">
        Details
      </h2>
      <dl className="cat-properties">
        <dt className="pl-muted">Kind</dt>
        <dd>{KINDS[item.kind]}</dd>
        <dt className="pl-muted">Lifecycle</dt>
        <dd>{item.lifecycle === 'live' ? LIFECYCLES.live : <StatusTag>{LIFECYCLES[item.lifecycle]}</StatusTag>}</dd>
        <dt className="pl-muted">Key</dt>
        <dd className="pl-key">{item.key}</dd>
        {properties.map(([name, value]) => {
          const href = typeof value === 'string' ? webAddress(value) : null;
          return [
            <dt key={`${name} name`} className="pl-muted">
              {name}
            </dt>,
            <dd key={name}>
              {href ? (
                <a href={href} target="_blank" rel="noopener noreferrer">
                  {String(value)}
                </a>
              ) : (
                String(value)
              )}
            </dd>,
          ];
        })}
      </dl>
    </section>
  );
}

function Owner({ item }: { item: ItemDetail }) {
  const { teams, teamName } = useTeams();
  const { personName } = usePersonName();
  const team = teams.data?.find((other) => other.key === item.owner);
  return (
    <section className="cat-aside" aria-labelledby="owner">
      <h2 id="owner" className="subheading">
        Who to ask
      </h2>
      {item.owner === null ? (
        <p>This item has no owner yet.</p>
      ) : (
        <>
          <div className="pl-row">
            <Avatar name={teamName(item.owner)} kind="thing" decorative />
            <span>
              <strong className="cat-wrap">{teamName(item.owner)}</strong>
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
