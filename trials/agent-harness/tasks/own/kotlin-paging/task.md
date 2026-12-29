`CustomerRepository.findAll()` loads every customer at once and will be removed. Put in its place

    fun find(page: PageRequest): Page<Customer>

with `data class PageRequest(val number: Int, val size: Int)` (numbers start at 0, size from 1 to 500, otherwise `IllegalArgumentException`) and `data class Page<T>(val items: List<T>, val total: Int, val hasNext: Boolean)`, both in the package `customers`. The order is by `id`.

Change every caller. `CustomerExport` and `BirthdayJob` still handle all customers, but ask for pages of 100 and stop when there is no next page. `CustomerSearch` keeps its behaviour. `findAll` must be gone.
