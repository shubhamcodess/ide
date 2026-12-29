`POST /orders` takes orders that make no sense. Refuse them with status 400 and the body `{"code": "invalid", "message": ...}` (our `ApiError`), and store nothing and tell no event.

- `customer` missing or blank: message `customer is needed`
- `lines` missing or empty: message `lines are needed`
- a line with a missing or blank `sku`: message `line 1: sku is needed`, with the number of the line, counted from 1
- a line with a `quantity` below 1 or above 999: message `line 1: quantity must be from 1 to 999`
- a line with a negative `unitCents`: message `line 1: unitCents must not be negative`

The first problem in this order counts, line by line. A body that is no valid JSON gives the same 400 with the message `body cannot be read`.
