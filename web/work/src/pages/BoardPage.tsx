import { useRef, useState } from 'react';
import {
  api,
  ApiError,
  Avatar,
  Banner,
  Button,
  Link,
  Loaded,
  navigate,
  PageHeader,
  Select,
  TextField,
  useData,
  useSearch,
  useSession,
  ReadOnly,
  useWorkspaces,
} from '@polder/ui';
import {
  applyMove,
  findCard,
  isFiltering,
  matches,
  targetAt,
  type Board,
  type Card,
  type Filters,
  type Target,
} from '../board';
import { CompleteCycle } from '../components/CompleteCycle';
import { MoveDialog } from '../components/MoveDialog';
import { QuickAdd } from '../components/QuickAdd';
import { useDrag } from '../components/useDrag';
import {
  daysLeft,
  etagOf,
  isConflict,
  itemHref,
  itemPath,
  PRIORITIES,
  PRIORITY_WORDS,
  projectPath,
  TYPE_WORDS,
  TYPES,
  useCycles,
  useNames,
  useOnChange,
  type Cycle,
  type Item,
  type ItemType,
  type Priority,
  type Project,
} from '../data';
import { PriorityLabel } from '../parts';

type Scope = 'cycle' | 'backlog' | 'all';

interface Pending {
  id: number;
  key: string;
  target: Target;
  /** Set when the server has said yes: how many moves it had said yes to by then. */
  at?: number;
  version?: number;
}

export const POLL_MS = 10_000;

export function BoardPage({ project }: { project: Project }) {
  const cycles = useCycles(project.key);
  if (cycles.data === undefined && cycles.error === undefined) {
    return (
      <>
        <PageHeader title="Board" />
        <Loaded data={cycles}>{() => null}</Loaded>
      </>
    );
  }
  return (
    <Columns
      project={project}
      active={cycles.data?.find((cycle) => cycle.state === 'active')}
      cycles={cycles.data ?? []}
      reloadCycles={cycles.refetch}
    />
  );
}

function refusal(key: string, error: unknown): { title: string; text: string } {
  const title = `${key} was not moved.`;
  if (isConflict(error)) {
    return { title, text: 'Someone else changed it just now. The board shows how it is; move it again if you still want to.' };
  }
  if (error instanceof ApiError && error.code === 'not_in_that_status') {
    return { title, text: 'The card next to that place has moved. The board is read again; try once more.' };
  }
  return { title, text: error instanceof ApiError ? `${error.title}. ${error.fix}` : 'Something went wrong.' };
}

function Columns({ project, active, cycles, reloadCycles }: {
  project: Project;
  active: Cycle | undefined;
  cycles: Cycle[];
  reloadCycles: () => Promise<void>;
}) {
  const { can, person: me } = useSession();
  const { people, name } = useNames();
  const { canChange, canMake } = useWorkspaces();
  const mine = canChange(project.workspace);
  const canWrite = can('items:write') && mine;
  const search = useSearch();
  const asked = (search.get('scope') as Scope | null) ?? 'cycle';
  const scope: Scope = asked === 'cycle' && !active ? 'all' : asked;
  const filters: Filters = {
    assignee: search.get('assignee') ?? '',
    type: (search.get('type') as ItemType | null) ?? '',
    priority: (search.get('priority') as Priority | null) ?? '',
    text: search.get('q') ?? '',
  };
  const filtering = isFiltering(filters);
  const [filtersOpen, setFiltersOpen] = useState(filtering);
  const [limit, setLimit] = useState(100);

  function setParam(key: string, value: string) {
    const next = new URLSearchParams(window.location.search);
    if (value) next.set(key, value);
    else next.delete(key);
    const query = next.toString();
    navigate(query ? `/?${query}` : '/', { replace: true });
  }

  const params = new URLSearchParams();
  if (scope === 'cycle') params.set('cycle', active!.id);
  if (scope === 'backlog') params.set('cycle', 'none');
  // A filter has to look at every card, so ask for as many as there can be.
  const wanted = filtering ? 500 : limit;
  if (wanted !== 100) params.set('limit', String(wanted));
  const query = params.toString();
  const path = `${projectPath(project.key)}/board${query ? `?${query}` : ''}`;

  /** How many moves the server has accepted, to know which answers include them. */
  const accepted = useRef(0);
  const board = useData(
    path,
    async (signal) => {
      const seen = accepted.current;
      return { seen, board: await api.get<Board>(path, { signal }) };
    },
    { pollMs: POLL_MS },
  );
  useOnChange(() => void board.refetch());
  // Asking for more cards is another request. The cards stay on screen while it runs.
  const last = useRef<{ scope: string; data: NonNullable<typeof board.data> }>(undefined);
  const scoped = `${scope} ${params.get('cycle') ?? ''}`;
  if (board.data) last.current = { scope: scoped, data: board.data };
  const data = board.data ?? (last.current?.scope === scoped ? last.current.data : undefined);

  const [pending, setPending] = useState<Pending[]>([]);
  const [refused, setRefused] = useState<{ title: string; text: string }>();
  const [said, setSaid] = useState('');
  const [moving, setMoving] = useState<string>();
  const [completing, setCompleting] = useState<Cycle>();
  const [frozen, setFrozen] = useState<Board | null>(null);
  const [hidden, setHidden] = useState<string>();
  const queue = useRef(Promise.resolve());
  const versions = useRef(new Map<string, number>());
  const nextId = useRef(0);
  const area = useRef<HTMLDivElement>(null);
  const focus = useRef<string>(undefined);

  const live =
    data &&
    pending
      .filter((move) => move.at === undefined || move.at > data.seen)
      .reduce((all, move) => applyMove(all, move.key, move.target, move.version), data.board);
  // While a card is dragged the board stands still, whatever a refresh brings.
  const full = frozen ?? live;
  const shown = full && {
    ...full,
    columns: full.columns.map((column) => ({ ...column, items: column.items.filter((card) => matches(card, filters)) })),
  };

  function move(card: Card, target: Target) {
    const id = ++nextId.current;
    setRefused(undefined);
    setPending((old) => [...old, { id, key: card.key, target }]);
    // One at a time, so that they arrive in the order they were made.
    queue.current = queue.current.then(async () => {
      const version = Math.max(card.version, versions.current.get(card.key) ?? 0);
      try {
        const item = await api.post<Item>(`${itemPath(card.key)}/move`, target, { ifMatch: etagOf(version) });
        versions.current.set(card.key, item.version);
        const at = ++accepted.current;
        setPending((old) => old.map((one) => (one.id === id ? { ...one, at, version: item.version } : one)));
      } catch (error) {
        // The card goes back, so keep the focus with it.
        if (document.activeElement?.getAttribute('data-move') === card.key) focus.current = card.key;
        setPending((old) => old.filter((one) => one.id !== id));
        setRefused(refusal(card.key, error));
        setSaid('');
      }
      await board.refetch();
    });
  }

  const announce = (key: string, column: string, place: number) => setSaid(`Moved ${key} to ${column}, place ${place}.`);

  const drag = useDrag({
    board: area,
    onStart: () => setFrozen(live ?? null),
    onEnd: () => setFrozen(null),
    onDrop: (key, place) => {
      const found = shown && findCard(shown, key);
      const column = shown?.columns.find((other) => other.id === place.column);
      if (!found || !column) return;
      if (found.column.id === column.id && found.index === place.index) return;
      const others = column.items.filter((card) => card.key !== key);
      move(found.card, targetAt(column.id, others, place.index));
      announce(key, column.name, place.index + 1);
    },
  });

  const movingCard = shown && moving ? findCard(shown, moving)?.card : undefined;
  const dragged = shown && drag.dragging ? findCard(shown, drag.dragging.key)?.card : undefined;
  const title = scope === 'cycle' ? active!.name : scope === 'backlog' ? 'Backlog board' : 'All items';

  return (
    <>
      <PageHeader
        title={title}
        actions={
          <div className="pl-row">
            <Button
              variant="secondary"
              aria-expanded={filtersOpen}
              aria-controls="board-filters"
              onClick={() => setFiltersOpen(!filtersOpen)}
            >
              {filtering ? 'Filter (on)' : 'Filter'}
            </Button>
            {scope === 'cycle' && can('projects:write') && mine && (
              <Button variant="secondary" onClick={() => setCompleting(active)}>
                Complete cycle
              </Button>
            )}
          </div>
        }
      >
        {scope === 'cycle' && (
          <>
            {active!.goal && `Goal: ${active!.goal} `}
            {daysLeft(active!.ends_on)}
          </>
        )}
        {scope === 'backlog' && 'Items that are not in a cycle.'}
        {scope === 'all' && (active ? 'Every item of this project.' : 'No cycle is active, so this is every item.')}
      </PageHeader>

      <ReadOnly workspace={project.workspace} />

      <div className="wk-scopes" role="group" aria-label="Which items">
        {(
          [
            ['cycle', 'Active cycle'],
            ['backlog', 'Backlog'],
            ['all', 'All'],
          ] as const
        ).map(([value, label]) => (
          <Button
            key={value}
            variant="secondary"
            aria-pressed={scope === value}
            disabled={value === 'cycle' && !active}
            onClick={() => setParam('scope', value === 'cycle' ? '' : value)}
          >
            {label}
          </Button>
        ))}
      </div>

      {filtersOpen && (
        <div className="wk-filters" id="board-filters">
          <TextField
            label="Search title or key"
            type="search"
            value={filters.text}
            onChange={(event) => setParam('q', event.target.value)}
          />
          <Select label="Assignee" value={filters.assignee} onChange={(event) => setParam('assignee', event.target.value)}>
            <option value="">Everyone</option>
            <option value={me.key}>Me</option>
            <option value="none">Nobody</option>
            {people
              .filter((person) => person.key !== me.key)
              .map((person) => (
                <option key={person.key} value={person.key}>
                  {person.name}
                </option>
              ))}
          </Select>
          <Select label="Type" value={filters.type} onChange={(event) => setParam('type', event.target.value)}>
            <option value="">All types</option>
            {TYPES.map((type) => (
              <option key={type} value={type}>
                {TYPE_WORDS[type]}
              </option>
            ))}
          </Select>
          <Select label="Priority" value={filters.priority} onChange={(event) => setParam('priority', event.target.value)}>
            <option value="">All priorities</option>
            {PRIORITIES.map((priority) => (
              <option key={priority} value={priority}>
                {PRIORITY_WORDS[priority]}
              </option>
            ))}
          </Select>
          {filtering && (
            <Button
              variant="quiet"
              onClick={() => navigate(scope === 'cycle' ? '/' : `/?scope=${scope}`, { replace: true })}
            >
              Clear filters
            </Button>
          )}
        </div>
      )}

      {refused && (
        <Banner
          tone="danger"
          title={refused.title}
          action={
            <Button variant="quiet" onClick={() => setRefused(undefined)}>
              Dismiss
            </Button>
          }
        >
          {refused.text}
        </Banner>
      )}
      {hidden && (
        <Banner tone="progress" title={`${hidden} is added.`}>
          The filters hide it.
        </Banner>
      )}
      <p className="pl-hidden" role="status">
        {said}
      </p>

      <Loaded data={{ ...board, data }}>
        {() => (
          <div
            className={drag.dragging ? 'wk-board wk-board--dragging' : 'wk-board'}
            ref={area}
            role="group"
            aria-label="Board"
          >
            {shown!.columns.map((column) => {
              const over = drag.dragging?.over?.column === column.id ? drag.dragging.over.index : -1;
              let position = 0;
              return (
                <section key={column.id} className="wk-col" data-column={column.id} aria-labelledby={`col-${column.id}`}>
                  <h2 id={`col-${column.id}`}>
                    {column.name}
                    <span>
                      {filtering ? `${column.items.length} of ${column.total}` : column.total}
                      <span className="pl-hidden"> cards</span>
                    </span>
                  </h2>
                  <ul>
                    {column.items.map((card) => {
                      const isDragged = drag.dragging?.key === card.key;
                      const marker = !isDragged && position++ === over;
                      return (
                        <li
                          key={card.key}
                          data-card={card.key}
                          className={[
                            'wk-card',
                            isDragged && 'wk-card--dragged',
                            marker && 'wk-card--drop-before',
                            canWrite && 'wk-card--movable',
                          ]
                            .filter(Boolean)
                            .join(' ')}
                          onPointerDown={canWrite ? (event) => drag.start(event, card.key) : undefined}
                        >
                          <Link className="wk-card__title" href={itemHref(card.key)} draggable={false}>
                            {card.title}
                          </Link>
                          <div className="wk-card__foot">
                            <PriorityLabel priority={card.priority} />
                            <span className="pl-key">{card.key}</span>
                            <span className="pl-muted">{TYPE_WORDS[card.type]}</span>
                            {card.assignee && <Avatar name={name(card.assignee)} size={24} />}
                          </div>
                          {canWrite && (
                            <button
                              type="button"
                              className="wk-card__move"
                              data-handle
                              data-move={card.key}
                              ref={(element) => {
                                // A moved card is drawn anew, so the focus is put back.
                                if (element && focus.current === card.key) {
                                  focus.current = undefined;
                                  setTimeout(() => element.focus(), 0);
                                }
                              }}
                              onClick={() => setMoving(card.key)}
                            >
                              <span aria-hidden="true">⠿</span> Move<span className="pl-hidden"> {card.key}</span>
                            </button>
                          )}
                        </li>
                      );
                    })}
                  </ul>
                  {over >= 0 && over >= position && <div className="wk-drop" aria-hidden="true" />}
                  {column.items.length === 0 && over < 0 && (
                    <p className="pl-muted wk-col__none">{filtering && column.total > 0 ? 'Nothing matches.' : 'No cards.'}</p>
                  )}
                  {column.more && (
                    <div className="wk-col__more">
                      <p className="pl-muted">
                        {filtering
                          ? `Only the first ${wanted} of ${column.total} cards are searched.`
                          : `Showing ${column.items.length} of ${column.total} cards.`}
                      </p>
                      {!filtering && limit < 500 && (
                        <Button variant="quiet" onClick={() => setLimit(500)}>
                          Show more<span className="pl-hidden"> of {column.name}</span>
                        </Button>
                      )}
                    </div>
                  )}
                  {canWrite && canMake && (
                    <QuickAdd
                      project={project.key}
                      status={column.id}
                      column={column.name}
                      cycle={scope === 'cycle' ? active!.id : null}
                      onAdded={(item) => {
                        setHidden(matches(item, filters) ? undefined : item.key);
                        setSaid(`Added ${item.key}.`);
                        void board.refetch();
                      }}
                    />
                  )}
                </section>
              );
            })}
          </div>
        )}
      </Loaded>

      {dragged && (
        <div className="wk-ghost" ref={drag.ghostRef} aria-hidden="true">
          <div>
            <span className="pl-key">{dragged.key}</span> {dragged.title}
          </div>
        </div>
      )}
      {movingCard && (
        <MoveDialog
          board={shown!}
          card={movingCard}
          onClose={() => setMoving(undefined)}
          onMove={(target, column, place) => {
            focus.current = movingCard.key;
            move(movingCard, target);
            announce(movingCard.key, column, place);
          }}
        />
      )}
      {completing && (
        <CompleteCycle
          cycle={cycles.find((cycle) => cycle.id === completing.id) ?? completing}
          cycles={cycles}
          onClose={() => setCompleting(undefined)}
          onChanged={() => {
            void reloadCycles();
            void board.refetch();
          }}
        />
      )}
    </>
  );
}
