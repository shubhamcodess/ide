A client that loses the connection sends its order again and we store it twice. Let `POST /orders` take the header `Idempotency-Key` (optional):

- The first request with a key makes the order and is answered with 201 as now.
- The same key with the same body again makes nothing new and tells no new event. It is answered with 200 and the order as it is now.
- The same key with another body is answered with 409 and `ApiError` with the code `key_reused`.
- Requests without the header, or with a blank one, work as before.
- When making the order fails, the key is free again.
- Two requests with the same key at the same time make one order only.
