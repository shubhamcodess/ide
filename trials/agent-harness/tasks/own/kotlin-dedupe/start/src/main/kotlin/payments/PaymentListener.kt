package payments

data class PaymentMessage(val id: String, val account: String, val cents: Long)

fun interface Ledger {
    fun book(account: String, cents: Long)
}

class PaymentListener(private val seen: SeenMessages, private val ledger: Ledger) {
    fun on(message: PaymentMessage) {
        ledger.book(message.account, message.cents)
    }
}
