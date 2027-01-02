import {
  api,
  EmptyState,
  LinkButton,
  Loaded,
  PageHeader,
  ProductIcon,
  productIcon,
  StatusTag,
  useData,
  useSession,
  serverOrigin,
} from '@polder/ui';

/** One item of `GET /v1/limits`. */
interface Limit {
  resource: string;
  /** Comes after the number, such as `items`. */
  what: string;
  most: number;
  /** Null for a limit that is not for the whole organisation. */
  used: number | null;
}

interface ProductLimits {
  id: string;
  name: string;
  /** To open the product when it does not say what its limits are. */
  address: string;
  /** Missing when you are not signed in there, or when it has an address of its own. */
  limits?: Limit[];
}

interface Product {
  id: string;
  name: string;
  address: string;
}

const LIMITS = '/v1/limits';

/**
 * What another product says. Not with `api`, because not being signed in there says nothing
 * about the session here. A product at another address does not get our cookie.
 */
async function ask(product: Product, signal?: AbortSignal): Promise<ProductLimits> {
  const { address } = product;
  const there = new URL(address, serverOrigin());
  if (there.origin !== serverOrigin()) return product;
  try {
    const answer = await fetch(`${there.pathname.replace(/\/$/, '')}${LIMITS}`, { signal });
    if (!answer.ok) return product;
    return { ...product, limits: ((await answer.json()) as { items: Limit[] }).items };
  } catch (error) {
    if (signal?.aborted) throw error;
    return product;
  }
}

async function load(signal?: AbortSignal): Promise<ProductLimits[]> {
  const [own, products] = await Promise.all([
    api.all<Limit>(LIMITS, { signal }),
    api.all<Product>('/v1/products', { signal }),
  ]);
  // All products of an installation have them or none has.
  if (own.length === 0) return [];
  const others = await Promise.all(products.map((product) => ask(product, signal)));
  return [{ id: 'hub', name: 'Polder Hub', address: '/', limits: own }, ...others];
}

const number = new Intl.NumberFormat('en');

/** What the organisation uses of each limit. */
export function LimitsPage() {
  const admin = useSession().can('accounts:write');
  return (
    <>
      <PageHeader title="Limits" column>
        What your organisation can keep, and how much of it you use. At a limit, everything that is there keeps working.
      </PageHeader>
      {admin ? <Limits /> : <EmptyState title="Only for admins">Ask an admin of your organisation.</EmptyState>}
    </>
  );
}

function Limits() {
  const found = useData(LIMITS, (signal) => load(signal));
  return (
    <Loaded data={found}>
      {(products) =>
        products.length === 0 ? (
          <EmptyState title="No limits">This installation does not limit what you can keep.</EmptyState>
        ) : (
          <div className="pl-usage">
            {products.map((product) => (
              <section key={product.id} className="pl-panel" aria-label={product.name}>
                <header>
                  <span aria-hidden="true">
                    <ProductIcon product={productIcon(product.id)} size={24} />
                  </span>
                  <h2>{product.name}</h2>
                </header>
                {product.limits ? <Usage limits={product.limits} /> : <Unknown product={product} />}
              </section>
            ))}
          </div>
        )
      }
    </Loaded>
  );
}

function Unknown({ product }: { product: ProductLimits }) {
  return (
    <div className="pl-row">
      <p className="pl-muted">Open {product.name} once to see what you use there.</p>
      <LinkButton variant="secondary" href={`${product.address}/#sign-in`}>
        Open {product.name}
      </LinkButton>
    </div>
  );
}

/** A bar for each limit on the whole organisation, and the limits on one thing under them. */
function Usage({ limits }: { limits: Limit[] }) {
  const each = limits.filter((limit) => limit.used === null);
  return (
    <>
      <ul>
        {limits.map(({ resource, what, most, used }) => {
          if (used === null) return null;
          const level = used >= most ? 'full' : used >= most * 0.8 ? 'almost' : 'fine';
          const amount = `${number.format(used)} of ${number.format(most)}`;
          return (
            <li key={resource}>
              <div className="pl-usage__label">
                <span>{capitalised(what)}</span>
                {level === 'full' && <StatusTag tone="danger">Full</StatusTag>}
                {level === 'almost' && <StatusTag tone="warning">Almost full</StatusTag>}
                <span className="pl-usage__amount">{amount}</span>
              </div>
              <div
                className={`pl-usage__bar pl-usage__bar--${level}`}
                role="meter"
                aria-label={what}
                aria-valuemin={0}
                aria-valuemax={most}
                aria-valuenow={Math.min(used, most)}
                aria-valuetext={amount}
              >
                {used > 0 && <span style={{ width: `${Math.min(used / most, 1) * 100}%` }} />}
              </div>
            </li>
          );
        })}
      </ul>
      {each.length > 0 && (
        <dl>
          {each.map(({ resource, what, most }) => (
            <div key={resource}>
              <dt>{capitalised(what)}</dt>
              <dd>at most {number.format(most)}</dd>
            </div>
          ))}
        </dl>
      )}
    </>
  );
}

/** `what` comes after a number, so it starts without a capital. */
function capitalised(what: string) {
  return what.charAt(0).toUpperCase() + what.slice(1);
}
