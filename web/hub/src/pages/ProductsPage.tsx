import { useState } from 'react';
import {
  api,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  LinkButton,
  Loaded,
  PageHeader,
  Time,
  useData,
  useSession,
} from '@polder/ui';
import { listProducts, type Product } from '../products';

/** The products of this Hub, and where you signed in. */
export function ProductsPage() {
  const { can } = useSession();
  const products = useData('/v1/products', listProducts);
  // Only the workspace that set up Hub connects and removes products, for everybody.
  const canConnect = products.data?.can_connect === true;
  const [removing, setRemoving] = useState<Product>();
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
        {({ items }) =>
          items.length === 0 ? (
            <EmptyState title="No product is connected yet">
              {canConnect
                ? 'Open a product in a browser and choose “Connect to Polder Hub”.'
                : 'An administrator of this server can connect one.'}
            </EmptyState>
          ) : (
            <div className="pl-scroll">
              <table className="pl-table">
                <thead>
                  <tr>
                    <th scope="col">Name</th>
                    <th scope="col">Address</th>
                    <th scope="col">You signed in</th>
                    <th scope="col">
                      <span className="pl-hidden">Open</span>
                    </th>
                    {canConnect && (
                      <>
                        <th scope="col">Last contact</th>
                        <th scope="col">Approved by</th>
                        <th scope="col">
                          <span className="pl-hidden">Actions</span>
                        </th>
                      </>
                    )}
                  </tr>
                </thead>
                <tbody>
                  {items.map((product) => (
                    <tr key={product.id}>
                      <th scope="row">
                        {product.name}
                      </th>
                      <td>{product.address}</td>
                      <td>
                        {product.last_sign_in_at ? (
                          <Time value={product.last_sign_in_at} />
                        ) : (
                          <span className="pl-muted">Not yet</span>
                        )}
                      </td>
                      <td>
                        <LinkButton href={`${product.address}/#sign-in`}>
                          Open<span className="pl-hidden"> {product.name}</span>
                        </LinkButton>
                      </td>
                      {canConnect && (
                        <>
                          <td>{product.last_contact_at && <Time value={product.last_contact_at} />}</td>
                          <td>{product.approved_by}</td>
                          <td>
                            <div className="pl-table__actions">
                              <Button variant="quiet" onClick={() => setRemoving(product)}>
                                Remove<span className="pl-hidden"> {product.name}</span>
                              </Button>
                            </div>
                          </td>
                        </>
                      )}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )
        }
      </Loaded>
      {removing && (
        <RemoveDialog
          product={removing}
          onClose={() => setRemoving(undefined)}
          onRemoved={() => {
            setRemoving(undefined);
            void products.refetch();
          }}
        />
      )}
    </>
  );
}

function RemoveDialog(props: { product: Product; onClose: () => void; onRemoved: () => void }) {
  const { product } = props;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  async function remove() {
    setBusy(true);
    setError(undefined);
    try {
      await api.delete(`/v1/products/${encodeURIComponent(product.id)}`);
      props.onRemoved();
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }
  return (
    <Dialog open title={`Remove ${product.name}`} onClose={props.onClose}>
      <div className="pl-stack">
        {error !== undefined && <ErrorState error={error} />}
        <p>
          Nobody can sign in to {product.name} with Polder Hub anymore. Open sessions keep working, and whoever runs the
          server can still get in with the sign-in command.
        </p>
        <div className="pl-actions">
          <Button variant="secondary" autoFocus onClick={props.onClose}>
            Cancel
          </Button>
          <Button variant="danger" busy={busy} onClick={() => void remove()}>
            Remove
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
