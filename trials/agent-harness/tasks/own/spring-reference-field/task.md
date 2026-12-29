Customers want their own order number on everything we send. Add an optional `reference` (a text) to orders:

- `POST /orders` takes `reference`, and every answer that holds an order gives it back (null when there is none).
- It is trimmed; a blank one counts as none.
- It is kept when the status of an order changes.
- `OrderCreated` has it as its last field, `reference`.
- `GET /orders?reference=X` finds only orders with exactly this reference, together with the other filters, and `total` counts only those.
- In the records `Order`, `NewOrder`, `OrderRequest` and `OrderResponse` it is the last field too. `new NewOrder(customer, lines)` with two values still works and means none.
