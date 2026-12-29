package messaging

import java.io.IOException
import org.assertj.core.api.Assertions.assertThat
import org.junit.jupiter.api.Test

class RetryMoreTest {
    private val letters = mutableListOf<DeadLetter>()
    private val slept = mutableListOf<Long>()
    private val sink = object : DeadLetters {
        override fun add(letter: DeadLetter) { letters.add(letter) }
    }
    private val record = Record("orders", "1", "{}")

    @Test
    fun `never above the longest delay and fractions are dropped`() {
        val policy = RetryPolicy(500, 5, 1.5, 1000)
        assertThat(policy.decide(2, RuntimeException())).isEqualTo(Decision.RetryAfter(7))
        assertThat(policy.decide(400, RuntimeException())).isEqualTo(Decision.RetryAfter(1000))
    }

    @Test
    fun `a child of a fatal class is fatal`() {
        val policy = RetryPolicy(5, 100, fatal = setOf(IllegalArgumentException::class))
        assertThat(policy.decide(1, NumberFormatException("x"))).isEqualTo(Decision.DeadLetter)
        assertThat(policy.decide(1, IllegalStateException("x"))).isEqualTo(Decision.RetryAfter(100))
    }

    @Test
    fun `a wrapped fatal error is fatal`() {
        val policy = RetryPolicy(5, 100, fatal = setOf(IOException::class))
        assertThat(policy.decide(1, RuntimeException("a", RuntimeException("b", IOException("c"))))).isEqualTo(Decision.DeadLetter)
    }

    @Test
    fun `an error without a message gives its class`() {
        val policy = RetryPolicy(5, 100, fatal = setOf(IllegalStateException::class))
        val consumer = RetryingConsumer(policy, sink, { slept.add(it) }) { throw IllegalStateException() }
        assertThat(consumer.accept(record)).isFalse()
        assertThat(slept).isEmpty()
        assertThat(letters.single().tries).isEqualTo(1)
        assertThat(letters.single().reason).endsWith("IllegalStateException")
    }

    @Test
    fun `one attempt means no second try`() {
        val consumer = RetryingConsumer(RetryPolicy(1, 10), sink, { slept.add(it) }) { error("x") }
        assertThat(consumer.accept(record)).isFalse()
        assertThat(slept).isEmpty()
    }
}
