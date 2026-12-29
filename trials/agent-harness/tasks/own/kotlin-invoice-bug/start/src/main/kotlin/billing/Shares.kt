package billing

import kotlin.math.roundToLong

/** Splits an amount by weights. */
object Shares {
    fun split(amount: Money, weights: List<Int>): List<Money> {
        val total = weights.sum()
        return weights.map { Money((amount.cents.toDouble() * it / total).roundToLong(), amount.currency) }
    }
}
