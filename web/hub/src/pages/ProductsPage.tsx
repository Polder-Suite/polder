import { api, EmptyState, LinkButton, Loaded, PageHeader, useData, useSession, useWorkspaces } from '@polder/ui';

/** One item of `GET /v1/products`. */
interface Product {
  id: string;
  name: string;
  /** A scheme and a host without a slash at the end. */
  address: string;
}

/** The products of this server. */
export function ProductsPage() {
  const { can, products: installed } = useSession();
  const { carry } = useWorkspaces();
  const products = useData('/v1/products', (signal) => api.all<Product>('/v1/products', { signal }));
  return (
    <>
      <PageHeader title="Products">Where you can sign in with Polder Hub.</PageHeader>
      {can('people:write') && (
        <p>
          <LinkButton variant="secondary" href="/people">
            Invite colleagues
          </LinkButton>
        </p>
      )}
      <Loaded data={products}>
        {(items) =>
          items.length === 0 ? (
            <EmptyState title="No products to open">
              The addresses of the products are not set on the server. Ask whoever runs it.
            </EmptyState>
          ) : (
            <div className="pl-scroll">
              <table className="pl-table">
                <thead>
                  <tr>
                    <th scope="col">Name</th>
                    <th scope="col">What it is for</th>
                    <th scope="col">
                      <span className="pl-hidden">Open</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {items.map((product) => (
                    <tr key={product.id}>
                      <th scope="row">{product.name}</th>
                      <td>{installed.find(({ key }) => key === product.id)?.description}</td>
                      <td>
                        <LinkButton href={carry(`${product.address}/#sign-in`)}>
                          Open<span className="pl-hidden"> {product.name}</span>
                        </LinkButton>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )
        }
      </Loaded>
    </>
  );
}
