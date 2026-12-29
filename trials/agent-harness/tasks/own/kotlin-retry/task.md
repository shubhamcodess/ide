A Kafka consumer must decide what happens with a record whose handler failed. Fill in `RetryPolicy.decide` and `RetryingConsumer.accept`.

- The delay before the next try is `firstDelay` after the first failure and grows by `factor` with each further failure, never above `maxDelay`. Fractions of a millisecond are dropped.
- After `maxAttempts` failures the record goes to the dead letters.
- An error whose class, or a parent class of it, is in `fatal` goes to the dead letters at once. The cause of an error counts as well: a wrapped fatal error is fatal.
- `accept` calls the handler until it succeeds or the policy gives up. Between tries it calls `sleep` with the delay. A dead letter holds the record, the number of tries and the message of the last error (the name of its class when it has none).
- `accept` returns true when the handler succeeded.
