package payments

data class PaymentMessage(val id: String, val account: String, val cents: Long)

fun interface Ledger {
    fun book(account: String, cents: Long)
}

class PaymentListener(private val seen: SeenMessages, private val ledger: Ledger) {
    fun on(message: PaymentMessage) {
        when (seen.check(message.id, "${message.account}|${message.cents}")) {
            Arrival.REPEATED -> return
            Arrival.CONFLICT -> throw IllegalStateException("${message.id} came with another content")
            Arrival.FIRST -> try {
                ledger.book(message.account, message.cents)
            } catch (e: Exception) {
                seen.forget(message.id)
                throw e
            }
        }
    }
}
