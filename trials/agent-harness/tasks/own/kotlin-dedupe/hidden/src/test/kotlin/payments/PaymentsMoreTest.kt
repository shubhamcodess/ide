package payments

import java.time.Duration
import org.assertj.core.api.Assertions.assertThat
import org.assertj.core.api.Assertions.assertThatThrownBy
import org.junit.jupiter.api.Test

class PaymentsMoreTest {
    private val clock = HandClock()
    private val seen = SeenMessages(Duration.ofSeconds(60), 3, clock)

    @Test
    fun `the end of the window is outside of it`() {
        seen.check("a", "1")
        clock.pass(59)
        assertThat(seen.check("a", "1")).isEqualTo(Arrival.REPEATED)
        clock.pass(1)
        assertThat(seen.check("a", "1")).isEqualTo(Arrival.FIRST)
    }

    @Test
    fun `the oldest goes when it is full`() {
        for (id in listOf("a", "b", "c")) { seen.check(id, "1"); clock.pass(1) }
        assertThat(seen.check("a", "1")).isEqualTo(Arrival.REPEATED)
        assertThat(seen.check("d", "1")).isEqualTo(Arrival.FIRST)
        assertThat(seen.check("b", "1")).isEqualTo(Arrival.REPEATED)
        assertThat(seen.check("a", "1")).isEqualTo(Arrival.FIRST)
    }

    @Test
    fun `an expired one makes room`() {
        seen.check("a", "1"); clock.pass(40)
        seen.check("b", "1"); seen.check("c", "1"); clock.pass(30)
        assertThat(seen.check("d", "1")).isEqualTo(Arrival.FIRST)
        assertThat(seen.check("b", "1")).isEqualTo(Arrival.REPEATED)
    }

    @Test
    fun `another amount is a conflict`() {
        val booked = mutableListOf<Long>()
        val listener = PaymentListener(seen) { _, cents -> booked.add(cents) }
        listener.on(PaymentMessage("m7", "DE1", 5))
        assertThatThrownBy { listener.on(PaymentMessage("m7", "DE1", 6)) }.isInstanceOf(IllegalStateException::class.java).hasMessageContaining("m7")
        assertThatThrownBy { listener.on(PaymentMessage("m7", "DE2", 5)) }.isInstanceOf(IllegalStateException::class.java)
        assertThat(booked).containsExactly(5L)
    }

    @Test
    fun `a failed booking is tried again`() {
        var calls = 0
        val listener = PaymentListener(seen) { _, _ -> if (++calls == 1) throw RuntimeException("database") }
        assertThatThrownBy { listener.on(PaymentMessage("m", "DE1", 5)) }.hasMessage("database")
        listener.on(PaymentMessage("m", "DE1", 5))
        listener.on(PaymentMessage("m", "DE1", 5))
        assertThat(calls).isEqualTo(2)
    }
}
