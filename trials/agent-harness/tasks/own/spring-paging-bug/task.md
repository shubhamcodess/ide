Support reports three problems with the list of orders, `GET /orders`:

1. "When I go through the pages, I see the first orders again and others never." 
2. "The number of orders for a customer is wrong when I also filter by status."
3. "Asking for page -1 or for a size of 0 gives an error 500." It should be status 400 with our `ApiError`, the code `invalid` and any message; the same for a size above 100.

Find the causes and repair them.
