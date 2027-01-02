import {
  api,
  EmptyState,
  LinkButton,
  Loaded,
  PageHeader,
  ProductIcon,
  productIcon,
  useData,
  useSession,
  useWorkspaces,
} from '@polder/ui';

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
      <PageHeader title="Products" column>Where you can sign in with Polder Hub.</PageHeader>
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
            <ul className="pl-tiles">
              {items.map((product) => {
                const about = installed.find(({ key }) => key === product.id)?.description;
                const icon = productIcon(product.id);
                return (
                  <li key={product.id}>
                    <a
                      className={`pl-tile pl-product--${icon}`}
                      href={carry(`${product.address}/#sign-in`)}
                      aria-label={`Open ${product.name}`}
                      aria-describedby={about ? `about-${product.id}` : undefined}
                    >
                      <span aria-hidden="true">
                        <ProductIcon product={icon} size={56} />
                      </span>
                      <strong>{product.name}</strong>
                      {about && <small id={`about-${product.id}`}>{about}</small>}
                    </a>
                  </li>
                );
              })}
            </ul>
          )
        }
      </Loaded>
    </>
  );
}
