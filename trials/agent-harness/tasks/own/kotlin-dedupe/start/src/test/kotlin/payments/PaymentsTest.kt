package payments

import java.time.Clock
import java.time.Duration
import java.time.Instant
import java.time.ZoneId
import java.time.ZoneOffset
import org.assertj.core.api.Assertions.assertThat
import org.junit.jupiter.api.Test

class HandClock(var now: Instant = Instant.parse("2026-01-01T00:00:00Z")) : Clock() {
    override fun getZone(): ZoneId = ZoneOffset.UTC
    override fun withZone(zone: ZoneId): Clock = this
    override fun instant(): Instant = now
    fun pass(seconds: Long) { now = now.plusSeconds(seconds) }
}

class PaymentsTest {
    private val clock = HandClock()
    private val seen = SeenMessages(Duration.ofSeconds(60), 3, clock)

    @Test
    fun `first, repeated and conflict`() {
        assertThat(seen.check("a", "1")).isEqualTo(Arrival.FIRST)
        assertThat(seen.check("a", "1")).isEqualTo(Arrival.REPEATED)
        assertThat(seen.check("a", "2")).isEqualTo(Arrival.CONFLICT)
    }

    @Test
    fun `forgotten after the window`() {
        seen.check("a", "1")
        clock.pass(61)
        assertThat(seen.check("a", "2")).isEqualTo(Arrival.FIRST)
    }

    @Test
    fun `a payment is booked once`() {
        val booked = mutableListOf<Long>()
        val listener = PaymentListener(seen) { _, cents -> booked.add(cents) }
        listener.on(PaymentMessage("m", "DE1", 5))
        listener.on(PaymentMessage("m", "DE1", 5))
        assertThat(booked).containsExactly(5L)
    }
}
