package customers

import java.time.LocalDate

fun interface Mailer {
    fun send(to: String, text: String)
}

class BirthdayJob(private val repository: CustomerRepository, private val mailer: Mailer) {
    /** Sends a mail to everybody whose birthday it is and gives the number of mails. */
    fun run(today: LocalDate): Int {
        val lucky = repository.findAll().filter {
            it.mail != null && it.born.month == today.month && it.born.dayOfMonth == today.dayOfMonth
        }
        lucky.forEach { mailer.send(it.mail!!, "Happy birthday, ${it.name}!") }
        return lucky.size
    }
}
