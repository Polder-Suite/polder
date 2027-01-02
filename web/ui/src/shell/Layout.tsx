import { useEffect, useRef, useState, type ComponentType, type MouseEvent } from 'react';
import { Button } from '../components/Button';
import { Avatar, Banner } from '../components/display';
import { Icon, type IconName } from '../components/Icon';
import type { Product } from '../components/ProductIcon';
import { EmptyState, LoadingState } from '../components/states';
import { HUB } from '../hub';
import { PeopleElsewhere } from '../PeopleElsewhere';
import { Link, matchPath, navigate, usePath, useSearch, type Route } from '../router';
import { useSession } from '../session';
import { TOKENS_PATH, TokensElsewhere } from '../TokensElsewhere';
import { useWorkspaces } from '../workspaces';
import { MenuSection } from './Menu';
import { PersonMenu } from './PersonMenu';
import { ProductMenu } from './ProductMenu';
import { WorkspaceMenu } from './WorkspaceMenu';

export interface NavItem {
  label: string;
  icon: IconName;
  href: string;
  /** Other path starts that belong to this item. */
  also?: string[];
  /** Hides the page for people without it. */
  permission?: string;
  /** Not the current item when this says no, although the path fits. */
  when?: (path: string, search: URLSearchParams) => boolean;
  /** Shown after the label, such as a `MenuCount`. */
  extra?: ComponentType;
}

export interface AccountPage extends Route {
  label: string;
  /** Hides it in the menu for people without it. */
  permission?: string;
}

export interface LayoutProps {
  product: Product;
  /** Such as `On-call`. */
  productName: string;
  /** In the header, between the name of the product and the person. Such as a search field. */
  header?: ComponentType;
  /** The main pages. */
  nav: NavItem[];
  /** What is in the product now, in the menu under the main pages. */
  menu?: ComponentType;
  /** The settings pages of the product. Those that every product has come after them. */
  settings?: NavItem[];
  routes: Route[];
  /** The pages in the menu of the person. */
  account?: AccountPage[];
}

/** What in an address belongs to one workspace. */
const OF_WORKSPACE = ['project', 'parent', 'page', 'workspace'];

/** Where a product had its People and Sign-in settings pages. */
const PEOPLE_PATHS = ['/people', '/sign-in-settings'];

/** Every product has these. Hub has its own. */
const SHARED_ITEMS: NavItem[] = [
  { label: 'API tokens', icon: 'link', href: TOKENS_PATH },
  { label: `People in ${HUB}`, icon: 'people', href: PEOPLE_PATHS[0]!, also: PEOPLE_PATHS, permission: 'accounts:write' },
];
const SHARED_ROUTES: Route[] = [
  { path: TOKENS_PATH, render: () => <TokensElsewhere /> },
  ...PEOPLE_PATHS.map((path) => ({ path, render: () => <PeopleElsewhere /> })),
];

function isCurrent(item: NavItem, path: string, search: URLSearchParams) {
  const fits = [item.href, ...(item.also ?? [])].some(
    (start) => path === start || (start !== '/' && path.startsWith(`${start}/`)),
  );
  return fits && (item.when?.(path, search) ?? true);
}

export function Layout({ product, productName, header: Header, nav, menu: Menu, settings = [], routes, account = [] }: LayoutProps) {
  const path = usePath();
  const search = useSearch();
  const session = useSession();
  const { organisation, can } = session;
  const workspaces = useWorkspaces();
  const [menuOpen, setMenuOpen] = useState(false);
  const main = useRef<HTMLElement>(null);
  const isShown = (item: { permission?: string }) => !item.permission || can(item.permission);
  const shown = useRef(path);
  const forProducts = product !== 'hub';
  const allSettings = [...settings, ...(forProducts ? SHARED_ITEMS : [])];
  const inSettings = allSettings.some((item) => isCurrent(item, path, search));
  const firstSettings = allSettings.find(isShown);

  /** A link leads elsewhere, so the menu of a narrow screen has done its work. */
  function chosen(event: MouseEvent) {
    if (!menuOpen || !(event.target as Element).closest('a')) return;
    setMenuOpen(false);
    main.current?.focus();
  }

  const link = (item: NavItem) => (
    <Link key={item.href} href={item.href} aria-current={isCurrent(item, path, search) ? 'page' : undefined}>
      <Icon name={item.icon} />
      {item.label}
      {item.extra && !workspaces.loading && <item.extra />}
    </Link>
  );

  useEffect(() => {
    setMenuOpen(false);
    // Tells a screen reader that there is a new page.
    if (shown.current !== path) main.current?.focus();
    shown.current = path;
  }, [path]);

  let page = <EmptyState title="This page does not exist">Check the address, or choose a page in the menu.</EmptyState>;
  let leave: string | undefined;
  for (const route of [...routes, ...(forProducts ? SHARED_ROUTES : []), ...account]) {
    const params = matchPath(route.path, path);
    if (params) {
      // A new path starts a new page, so that no state from the old one stays behind.
      page = <div className="pl-stack" key={path}>{route.render(params)}</div>;
      leave = route.leave;
      break;
    }
  }

  // Nothing is asked before it is known which workspace is chosen.
  if (workspaces.loading) page = <LoadingState />;

  function choose(key: string) {
    workspaces.choose(key);
    // The page of one thing shows something of the old workspace, so go to the list.
    if (leave !== undefined) return navigate(leave);
    const query = new URLSearchParams(window.location.search);
    const before = query.toString();
    OF_WORKSPACE.forEach((name) => query.delete(name));
    if (query.toString() === before) return;
    navigate(query.size ? `${path}?${query}` : path, { replace: true });
  }

  return (
    <div className="pl-app">
      <a className="pl-skip" href="#main">
        Skip to content
      </a>
      <header className="pl-top">
        <Button
          variant="quiet"
          icon="menu"
          label="Menu"
          className="pl-top__menu"
          aria-expanded={menuOpen}
          aria-controls="side-nav"
          onClick={() => setMenuOpen(!menuOpen)}
        />
        <ProductMenu product={product} productName={productName} />
        {Header && !workspaces.loading && <Header />}
        <PersonMenu pages={account.filter(isShown)} />
      </header>
      <div className="pl-body">
        <nav
          id="side-nav"
          className={menuOpen ? 'pl-side pl-side--open' : 'pl-side'}
          aria-label={productName}
          onClick={chosen}
          onKeyDown={(event) => event.key === 'Escape' && setMenuOpen(false)}
        >
          <div className="pl-side__inner">
            {workspaces.many ? (
              <WorkspaceMenu onChoose={choose} />
            ) : (
              <div className="pl-side__head">
                <Avatar name={organisation.name} kind="organisation" size={32} decorative />
                <div>
                  {organisation.name}
                  <small>{productName}</small>
                </div>
              </div>
            )}
            <div className="pl-side__scroll">
              {inSettings ? (
                <>
                  <Link href="/" className="pl-side__back">
                    <Icon name="chevron" />
                    Back to {productName}
                  </Link>
                  <MenuSection title="Settings">{allSettings.filter(isShown).map(link)}</MenuSection>
                </>
              ) : (
                <>
                  {nav.filter(isShown).map(link)}
                  {Menu && !workspaces.loading && <Menu />}
                </>
              )}
            </div>
            {!inSettings && firstSettings && (
              <div className="pl-side__foot">
                <Link href={firstSettings.href}>
                  <Icon name="settings" />
                  Settings
                </Link>
              </div>
            )}
          </div>
        </nav>
        <main className="pl-main" id="main" ref={main} tabIndex={-1}>
          {workspaces.error !== undefined && (
            <Banner
              tone="warning"
              title="The workspaces could not be loaded."
              action={
                <Button variant="secondary" onClick={workspaces.retry}>
                  Try again
                </Button>
              }
            >
              Everything is shown.
            </Banner>
          )}
          {!workspaces.loading && forProducts && workspaces.current === null && workspaces.error === undefined && (
            <Banner tone="warning" title="You cannot see any workspace.">
              An admin of your organisation can add you to one.
            </Banner>
          )}
          {page}
        </main>
      </div>
    </div>
  );
}
