package messaging

data class Record(val topic: String, val key: String, val value: String)

data class DeadLetter(val record: Record, val tries: Int, val reason: String)

interface DeadLetters {
    fun add(letter: DeadLetter)
}

class RetryingConsumer(
    private val policy: RetryPolicy,
    private val deadLetters: DeadLetters,
    private val sleep: (Long) -> Unit,
    private val handler: (Record) -> Unit,
) {
    fun accept(record: Record): Boolean = TODO()
}
