package payments

import java.time.Clock
import java.time.Duration

enum class Arrival { FIRST, REPEATED, CONFLICT }

class SeenMessages(
    private val window: Duration,
    private val capacity: Int,
    private val clock: Clock,
) {
    fun check(id: String, payload: String): Arrival = TODO()
}
