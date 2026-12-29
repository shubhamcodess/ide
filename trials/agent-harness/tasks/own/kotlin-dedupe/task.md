Messages may arrive twice. Fill in `SeenMessages` and use it in `PaymentListener`.

- `SeenMessages.check(id, payload)` gives `FIRST` when the id was not seen within the last `window`, `REPEATED` when it was seen with the same payload, and `CONFLICT` when it was seen with another payload.
- An id is remembered for `window` from its first arrival; repeating it does not make that longer. Exactly at the end of the window it is forgotten.
- At most `capacity` ids are remembered. When one more comes, the oldest is forgotten.
- `PaymentListener.on` books a payment only for `FIRST`. For `CONFLICT` it throws `IllegalStateException` with the id in its message. When the booking fails with an exception, the id must be forgotten again so that the next delivery is booked.
