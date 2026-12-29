Add `GET /orders/{id}/total`. The answer is `{"orderId": 1, "cents": 1900, "discountCents": 100}`: `cents` is what the customer pays after the discount.

The discount: 5 % of the sum of the lines when that sum is at least 10,000 cents, 10 % when it is at least 50,000 cents, rounded down to a cent. A cancelled order costs 0 with a discount of 0. An unknown order is answered with 404 as elsewhere.

The calculation belongs in the module `orders`, not in the controller. What `OrderCreated` tells does not change.
