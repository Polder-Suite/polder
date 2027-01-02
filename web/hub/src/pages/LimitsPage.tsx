import { EmptyState, Loaded, LinkButton, PageHeader, StatusTag, useData, useSession, api } from '@polder/ui';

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
  const { name, address } = product;
  const there = new URL(address, window.location.href);
  if (there.origin !== window.location.origin) return { name, address };
  try {
    const answer = await fetch(`${there.pathname.replace(/\/$/, '')}${LIMITS}`, { signal });
    if (!answer.ok) return { name, address };
    return { name, address, limits: ((await answer.json()) as { items: Limit[] }).items };
  } catch (error) {
    if (signal?.aborted) throw error;
    return { name, address };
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
  return [{ name: 'Polder Hub', address: '/', limits: own }, ...others];
}

const number = new Intl.NumberFormat('en');

/** What the organisation uses of each limit. */
export function LimitsPage() {
  const admin = useSession().can('accounts:write');
  return (
    <>
      <PageHeader title="Limits">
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
          products.map((product) => (
            <section key={product.name} aria-label={product.name}>
              <h2>{product.name}</h2>
              {product.limits ? <Table limits={product.limits} /> : <Unknown product={product} />}
            </section>
          ))
        )
      }
    </Loaded>
  );
}

function Unknown({ product }: { product: ProductLimits }) {
  return (
    <p>
      Open {product.name} once to see what you use there.{' '}
      <LinkButton variant="secondary" href={`${product.address}/#sign-in`}>
        Open {product.name}
      </LinkButton>
    </p>
  );
}

function Table({ limits }: { limits: Limit[] }) {
  return (
    <div className="pl-scroll">
      <table className="pl-table">
        <thead>
          <tr>
            <th scope="col">Limit</th>
            <th scope="col">You use</th>
          </tr>
        </thead>
        <tbody>
          {limits.map(({ resource, what, most, used }) => (
            <tr key={resource}>
              <th scope="row">
                {number.format(most)} {what}
              </th>
              <td>
                {used === null ? <span className="pl-muted">Counted for each</span> : number.format(used)}{' '}
                {used !== null && used >= most && <StatusTag tone="danger">Full</StatusTag>}
                {used !== null && used < most && used >= most * 0.8 && <StatusTag tone="warning">Almost full</StatusTag>}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
