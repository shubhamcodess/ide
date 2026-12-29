package messaging

import kotlin.math.pow
import kotlin.reflect.KClass

sealed interface Decision {
    data class RetryAfter(val millis: Long) : Decision
    data object DeadLetter : Decision
}

class RetryPolicy(
    val maxAttempts: Int,
    val firstDelay: Long,
    val factor: Double = 2.0,
    val maxDelay: Long = 60_000,
    val fatal: Set<KClass<out Throwable>> = emptySet(),
) {
    fun decide(failures: Int, error: Throwable): Decision {
        val isFatal = generateSequence(error) { it.cause }.take(50).any { e -> fatal.any { it.java.isInstance(e) } }
        if (isFatal || failures >= maxAttempts) return Decision.DeadLetter
        return Decision.RetryAfter((firstDelay * factor.pow(failures - 1)).coerceAtMost(maxDelay.toDouble()).toLong())
    }
}
