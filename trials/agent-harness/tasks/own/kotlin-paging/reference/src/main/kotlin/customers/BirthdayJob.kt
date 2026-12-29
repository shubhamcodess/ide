package customers

import java.time.LocalDate

fun interface Mailer {
    fun send(to: String, text: String)
}

class BirthdayJob(private val repository: CustomerRepository, private val mailer: Mailer) {
    fun run(today: LocalDate): Int {
        val lucky = repository.each().filter {
            it.mail != null && it.born.month == today.month && it.born.dayOfMonth == today.dayOfMonth
        }.toList()
        lucky.forEach { mailer.send(it.mail!!, "Happy birthday, ${it.name}!") }
        return lucky.size
    }
}
