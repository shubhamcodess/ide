package messaging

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
    /** What to do after the failure number [failures] (the first one is 1). */
    fun decide(failures: Int, error: Throwable): Decision = TODO()
}
