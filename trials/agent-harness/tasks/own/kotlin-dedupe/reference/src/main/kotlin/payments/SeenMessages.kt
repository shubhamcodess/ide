package payments

import java.time.Clock
import java.time.Duration
import java.time.Instant

enum class Arrival { FIRST, REPEATED, CONFLICT }

class SeenMessages(
    private val window: Duration,
    private val capacity: Int,
    private val clock: Clock,
) {
    private class Entry(val payload: String, val at: Instant)
    private val entries = LinkedHashMap<String, Entry>()

    fun check(id: String, payload: String): Arrival {
        val now = clock.instant()
        entries.values.removeIf { !it.at.plus(window).isAfter(now) }
        entries[id]?.let { return if (it.payload == payload) Arrival.REPEATED else Arrival.CONFLICT }
        while (entries.size >= capacity) entries.remove(entries.keys.first())
        entries[id] = Entry(payload, now)
        return Arrival.FIRST
    }

    fun forget(id: String) {
        entries.remove(id)
    }
}
