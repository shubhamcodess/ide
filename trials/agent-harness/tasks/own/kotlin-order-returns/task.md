Customers may send orders back. Add this to the order's life:

- A new status `RETURN_REQUESTED`, reached only from `DELIVERED` by `Order.requestReturn(reason, at)`, and only up to 14 days after the delivery (exactly 14 days is still fine). Later it throws `OrderException` with the message `return period is over`. A blank reason throws `OrderException` with `a reason is needed`.
- A new status `RETURNED`, reached only from `RETURN_REQUESTED` by `Order.confirmReturn(at)`. It adds an `OrderEvent.Refunded` with the paid amount.
- `Order.rejectReturn(at)` puts an order from `RETURN_REQUESTED` back to `DELIVERED`. After a rejection a return cannot be asked for again: `OrderException` with `return was rejected before`.
- Every change of status is in the history as before, and not allowed changes fail as before.
- `OrderReport.summary` counts returned orders and leaves their amount out of the revenue. Orders with a requested return still count as revenue.
