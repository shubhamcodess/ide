package messaging

import org.assertj.core.api.Assertions.assertThat
import org.junit.jupiter.api.Test

class RetryTest {
    private val letters = mutableListOf<DeadLetter>()
    private val slept = mutableListOf<Long>()
    private val sink = object : DeadLetters {
        override fun add(letter: DeadLetter) { letters.add(letter) }
    }
    private val record = Record("orders", "1", "{}")

    @Test
    fun `the delay grows`() {
        val policy = RetryPolicy(5, 100)
        assertThat(policy.decide(1, RuntimeException())).isEqualTo(Decision.RetryAfter(100))
        assertThat(policy.decide(3, RuntimeException())).isEqualTo(Decision.RetryAfter(400))
    }

    @Test
    fun `gives up after the last attempt`() {
        val consumer = RetryingConsumer(RetryPolicy(3, 10), sink, { slept.add(it) }) { error("broken") }
        assertThat(consumer.accept(record)).isFalse()
        assertThat(slept).containsExactly(10L, 20L)
        assertThat(letters).containsExactly(DeadLetter(record, 3, "broken"))
    }

    @Test
    fun `a success ends it`() {
        var calls = 0
        val consumer = RetryingConsumer(RetryPolicy(3, 10), sink, { slept.add(it) }) { if (++calls < 2) error("x") }
        assertThat(consumer.accept(record)).isTrue()
        assertThat(letters).isEmpty()
    }
}
