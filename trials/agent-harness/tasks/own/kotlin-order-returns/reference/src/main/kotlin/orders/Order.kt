package orders

import java.time.Duration
import java.time.Instant

enum class OrderStatus { NEW, PAID, SHIPPED, DELIVERED, CANCELLED, RETURN_REQUESTED, RETURNED }

class OrderException(message: String) : RuntimeException(message)

sealed interface OrderEvent {
    val at: Instant

    data class StatusChanged(val from: OrderStatus, val to: OrderStatus, override val at: Instant) : OrderEvent
    data class Refunded(val cents: Long, override val at: Instant) : OrderEvent
}

class Order(val id: String, val cents: Long) {
    var status: OrderStatus = OrderStatus.NEW
        private set
    private var delivered: Instant? = null
    private var rejected = false

    private val events = mutableListOf<OrderEvent>()
    val history: List<OrderEvent> get() = events.toList()

    fun pay(at: Instant) = moveTo(OrderStatus.PAID, at)

    fun ship(at: Instant) = moveTo(OrderStatus.SHIPPED, at)

    fun deliver(at: Instant) {
        if (status != OrderStatus.SHIPPED) throw OrderException("$status cannot become ${OrderStatus.DELIVERED}")
        moveTo(OrderStatus.DELIVERED, at)
        delivered = at
    }

    fun cancel(at: Instant) = moveTo(OrderStatus.CANCELLED, at)

    fun requestReturn(reason: String, at: Instant) {
        if (status != OrderStatus.DELIVERED) throw OrderException("$status cannot become ${OrderStatus.RETURN_REQUESTED}")
        if (rejected) throw OrderException("return was rejected before")
        if (reason.isBlank()) throw OrderException("a reason is needed")
        if (Duration.between(delivered, at) > Duration.ofDays(14)) throw OrderException("return period is over")
        moveTo(OrderStatus.RETURN_REQUESTED, at)
    }

    fun confirmReturn(at: Instant) {
        moveTo(OrderStatus.RETURNED, at)
        events += OrderEvent.Refunded(cents, at)
    }

    fun rejectReturn(at: Instant) {
        if (status != OrderStatus.RETURN_REQUESTED) throw OrderException("$status cannot become ${OrderStatus.DELIVERED}")
        moveTo(OrderStatus.DELIVERED, at)
        rejected = true
    }

    private fun moveTo(next: OrderStatus, at: Instant) {
        if (!Transitions.allowed(status, next)) throw OrderException("$status cannot become $next")
        events += OrderEvent.StatusChanged(status, next, at)
        status = next
    }
}
