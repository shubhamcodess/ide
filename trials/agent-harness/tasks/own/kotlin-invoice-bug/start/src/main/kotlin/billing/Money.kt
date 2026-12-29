package billing

import java.math.BigDecimal
import java.math.RoundingMode

data class Money(val cents: Long, val currency: String = "EUR") : Comparable<Money> {
    operator fun plus(other: Money): Money {
        require(currency == other.currency) { "$currency and ${other.currency} do not mix" }
        return copy(cents = cents + other.cents)
    }

    operator fun minus(other: Money) = this + other.copy(cents = -other.cents)

    override fun compareTo(other: Money): Int = cents.compareTo(other.cents)

    override fun toString(): String = "${BigDecimal.valueOf(cents, 2)} $currency"

    companion object {
        fun of(text: String, currency: String = "EUR") =
            Money(BigDecimal(text).setScale(2, RoundingMode.HALF_UP).unscaledValue().toLong(), currency)
    }
}
