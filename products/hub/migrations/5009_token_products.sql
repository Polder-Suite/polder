-- What a token may do in each product. What it may do in Hub itself stays on the token.

CREATE TABLE token_products (
    token_id     text NOT NULL REFERENCES tokens (id) ON DELETE CASCADE,
    product      text NOT NULL,
    permissions  text[] NOT NULL,
    -- Told by the product. Not exact.
    last_used_at timestamptz,
    PRIMARY KEY (token_id, product)
);
CREATE INDEX token_products_of_product ON token_products (product);
