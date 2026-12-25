#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Entities, repository methods and queries as SQL, the same for Java and Kotlin.

use std::path::Path;
use std::sync::Arc;

use core_kernel::{Kernel, KernelConfig};
use serde_json::{Value, json};

const POM: &str = "<project><modelVersion>4.0.0</modelVersion><groupId>com.shop</groupId><artifactId>shop</artifactId><version>1</version><dependencies><dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-data-jpa</artifactId><version>3.5.11</version></dependency></dependencies></project>";

const JAVA: &[(&str, &str)] = &[
    (
        "Order.java",
        r#"package com.shop;
import jakarta.persistence.*;
import java.util.*;
@Entity
@Table(name = "orders", indexes = { @Index(name = "ix", columnList = "placedAt, status"), @Index(columnList = "code", unique = true) })
public class Order extends Base {
    @Column(name = "code", length = 40, nullable = false)
    private String code;
    private java.time.LocalDateTime placedAt;
    @Enumerated(EnumType.STRING)
    private Status status;
    private Level level;
    @ManyToOne(optional = false)
    private Customer customer;
    @OneToMany(mappedBy = "order")
    private List<OrderItem> items;
    @ManyToMany
    @JoinTable(name = "order_tag", joinColumns = @JoinColumn(name = "order_ref"), inverseJoinColumns = @JoinColumn(name = "tag_ref"))
    private Set<Tag> tags;
    @Embedded
    @AttributeOverrides({ @AttributeOverride(name = "city", column = @Column(name = "ship_city")) })
    private Address shipTo;
    @ElementCollection
    private Set<String> notes;
    @Transient
    private int shown;
    private transient int kept;
    private static int count;
}
enum Status { OPEN, PAID }
enum Level { LOW, HIGH }
"#,
    ),
    (
        "Base.java",
        "package com.shop;\nimport jakarta.persistence.*;\n@MappedSuperclass\npublic abstract class Base { @Id @GeneratedValue private Long id; @Version private int version; }\n",
    ),
    (
        "Address.java",
        "package com.shop;\nimport jakarta.persistence.*;\n@Embeddable\npublic class Address { private String street; private String city; }\n",
    ),
    (
        "Customer.java",
        "package com.shop;\nimport jakarta.persistence.*;\n@Entity\npublic class Customer extends Base { private String fullName; private boolean active; @ManyToOne @JoinColumn(name = \"country_code\") private Country country; }\n",
    ),
    (
        "Country.java",
        "package com.shop;\nimport jakarta.persistence.*;\n@Entity\npublic class Country { private String name; @Id @Column(name = \"iso\") private String code; }\n",
    ),
    (
        "OrderItem.java",
        "package com.shop;\nimport jakarta.persistence.*;\n@Entity\npublic class OrderItem extends Base { @ManyToOne private Order order; private String product; private int amount; }\n",
    ),
    (
        "Tag.java",
        "package com.shop;\nimport jakarta.persistence.*;\n@Entity\npublic class Tag extends Base { private String name; @ManyToMany(mappedBy = \"tags\") private java.util.List<Order> orders; }\n",
    ),
    (
        "Vehicle.java",
        "package com.shop;\nimport jakarta.persistence.*;\n@Entity\n@Inheritance(strategy = InheritanceType.JOINED)\npublic class Vehicle extends Base { private String plate; }\n",
    ),
    (
        "Car.java",
        "package com.shop;\nimport jakarta.persistence.*;\n@Entity\npublic class Car extends Vehicle { private int doors; }\n",
    ),
    (
        "Payment.java",
        "package com.shop;\nimport jakarta.persistence.*;\n@Entity\npublic class Payment extends Base { private int cents; }\n",
    ),
    (
        "CardPayment.java",
        "package com.shop;\nimport jakarta.persistence.*;\n@Entity\n@DiscriminatorValue(\"CARD\")\npublic class CardPayment extends Payment { private String last4; }\n",
    ),
    (
        "OrderStore.java",
        r#"package com.shop;
import org.springframework.data.jpa.repository.*;
import org.springframework.data.repository.query.Param;
import java.util.*;
public interface OrderStore extends JpaRepository<Order, Long> {
    List<Order> findByStatusAndCustomerFullNameContainingIgnoreCase(Status status, String name);
    List<Order> findTop3ByShipToCityOrderByPlacedAtDesc(String city);
    long countByLevelIn(List<Level> levels);
    List<Order> findByItemsProduct(String product);
    void deleteByCode(String code);
    List<Order> findByColour(String c);
    @Query("select o from Order o join fetch o.customer c where c.country.code = :code and o.status = com.shop.Status.PAID")
    List<Order> paid(@Param("code") String country);
    @Query(value = "select * from orders where code = ?1 and placed_at::date = ?2", nativeQuery = true)
    List<Order> raw(String code, java.time.LocalDate day);
    @Query("""
        select new com.shop.Total(c.fullName, count(o), max(o.level))
        from Order o join o.customer c
        where o.items is not empty and size(o.tags) > 1
        group by c.fullName
        """)
    List<Total> totals();
    @Modifying
    @Query("update Order o set o.level = com.shop.Level.HIGH where o.customer = :who")
    int raise(Customer who);
    default int own() { return 1; }
}
"#,
    ),
];

const KOTLIN: &[(&str, &str)] = &[
    (
        "Order.kt",
        r#"package com.shop
import jakarta.persistence.*
@Entity
@Table(name = "orders", indexes = [Index(name = "ix", columnList = "placedAt, status"), Index(columnList = "code", unique = true)])
class Order(
    @Column(name = "code", length = 40, nullable = false)
    var code: String,
    var placedAt: java.time.LocalDateTime? = null,
    @field:Enumerated(EnumType.STRING)
    var status: Status,
    var level: Level,
    @ManyToOne(optional = false)
    var customer: Customer,
) : Base() {
    @OneToMany(mappedBy = "order")
    var items: MutableList<OrderItem> = mutableListOf()
    @ManyToMany
    @JoinTable(name = "order_tag", joinColumns = [JoinColumn(name = "order_ref")], inverseJoinColumns = [JoinColumn(name = "tag_ref")])
    var tags: MutableSet<Tag> = mutableSetOf()
    @Embedded
    @AttributeOverrides(AttributeOverride(name = "city", column = Column(name = "ship_city")))
    var shipTo: Address? = null
    @ElementCollection
    var notes: MutableSet<String> = mutableSetOf()
    @Transient
    var shown: Int = 0
    val label: String get() = code
    val later: String by lazy { code }
    companion object { const val COUNT = 1 }
}
enum class Status { OPEN, PAID }
enum class Level { LOW, HIGH }
"#,
    ),
    (
        "Base.kt",
        "package com.shop\nimport jakarta.persistence.*\n@MappedSuperclass\nabstract class Base { @Id @GeneratedValue var id: Long? = null\n @Version var version: Int = 0 }\n",
    ),
    (
        "Address.kt",
        "package com.shop\nimport jakarta.persistence.*\n@Embeddable\nclass Address(var street: String, var city: String)\n",
    ),
    (
        "Customer.kt",
        "package com.shop\nimport jakarta.persistence.*\n@Entity\nclass Customer(var fullName: String, var active: Boolean, @ManyToOne @JoinColumn(name = \"country_code\") var country: Country?) : Base()\n",
    ),
    (
        "Country.kt",
        "package com.shop\nimport jakarta.persistence.*\n@Entity\nclass Country(var name: String, @Id @Column(name = \"iso\") var code: String)\n",
    ),
    (
        "OrderItem.kt",
        "package com.shop\nimport jakarta.persistence.*\n@Entity\nclass OrderItem(@ManyToOne var order: Order, var product: String, var amount: Int) : Base()\n",
    ),
    (
        "Tag.kt",
        "package com.shop\nimport jakarta.persistence.*\n@Entity\nclass Tag(var name: String) : Base() { @ManyToMany(mappedBy = \"tags\") var orders: MutableList<Order> = mutableListOf() }\n",
    ),
    (
        "Vehicle.kt",
        "package com.shop\nimport jakarta.persistence.*\n@Entity\n@Inheritance(strategy = InheritanceType.JOINED)\nopen class Vehicle(var plate: String) : Base()\n",
    ),
    (
        "Car.kt",
        "package com.shop\nimport jakarta.persistence.*\n@Entity\nclass Car(var doors: Int) : Vehicle(\"\")\n",
    ),
    (
        "Payment.kt",
        "package com.shop\nimport jakarta.persistence.*\n@Entity\nopen class Payment(var cents: Int) : Base()\n",
    ),
    (
        "CardPayment.kt",
        "package com.shop\nimport jakarta.persistence.*\n@Entity\n@DiscriminatorValue(\"CARD\")\nclass CardPayment(var last4: String) : Payment(0)\n",
    ),
    (
        "OrderStore.kt",
        r#"package com.shop
import org.springframework.data.jpa.repository.*
import org.springframework.data.repository.query.Param
interface OrderStore : JpaRepository<Order, Long> {
    fun findByStatusAndCustomerFullNameContainingIgnoreCase(status: Status, name: String): List<Order>
    fun findTop3ByShipToCityOrderByPlacedAtDesc(city: String): List<Order>
    fun countByLevelIn(levels: List<Level>): Long
    fun findByItemsProduct(product: String): List<Order>
    fun deleteByCode(code: String)
    fun findByColour(c: String): List<Order>
    @Query("select o from Order o join fetch o.customer c where c.country.code = :code and o.status = com.shop.Status.PAID")
    fun paid(@Param("code") country: String): List<Order>
    @Query(value = "select * from orders where code = ?1 and placed_at::date = ?2", nativeQuery = true)
    fun raw(code: String, day: java.time.LocalDate): List<Order>
    @Query("""
        select new com.shop.Total(c.fullName, count(o), max(o.level))
        from Order o join o.customer c
        where o.items is not empty and size(o.tags) > 1
        group by c.fullName
        """)
    fun totals(): List<Total>
    @Modifying
    @Query("update Order o set o.level = com.shop.Level.HIGH where o.customer = :who")
    fun raise(who: Customer): Int
    fun own(): Int = 1
}
"#,
    ),
];

struct Shop {
    dir: tempfile::TempDir,
    kernel: Kernel,
    lead: &'static str,
    ext: &'static str,
    files: &'static [(&'static str, &'static str)],
}

impl Shop {
    async fn new(kotlin: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (lead, ext, files) = if kotlin {
            ("src/main/kotlin/com/shop", "kt", KOTLIN)
        } else {
            ("src/main/java/com/shop", "java", JAVA)
        };
        let write = |rel: &str, text: &str| {
            let p = dir.path().join("shop").join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        write("pom.xml", POM);
        for (n, t) in files {
            write(&format!("{lead}/{n}"), t);
        }
        let mut c = KernelConfig::new(core_settings::Paths::under(dir.path().join("home")));
        c.secrets = Arc::new(core_secrets::MemoryStore::default());
        c.api_enabled = false;
        c.snapshot_every = 0;
        c.modules = vec![mod_spring::SpringModule::bundle()];
        let kernel = Kernel::start(c).await.unwrap();
        Self {
            dir,
            kernel,
            lead,
            ext,
            files,
        }
    }
    fn root(&self) -> std::path::PathBuf {
        Path::new(self.dir.path()).join("shop")
    }
    fn at(&self, file: &str, word: &str) -> Value {
        let name = format!("{file}.{}", self.ext);
        let text = self.files.iter().find(|f| f.0 == name).unwrap().1;
        let line = text.lines().position(|l| l.contains(word)).unwrap();
        json!({ "root": self.root(), "path": format!("{}/{name}", self.lead), "line": line, "engine": "postgresql" })
    }
    async fn call(&self, cmd: &str, p: Value) -> Value {
        self.kernel.handle().plugins().invoke(cmd, p).await.unwrap()
    }
    async fn entity(&self, name: &str) -> Value {
        let word = format!("class {name}");
        let r = self.call("spring.entity", self.at(name, &word)).await;
        assert!(r["why"].is_null(), "{r}");
        r["entity"].clone()
    }
    async fn method(&self, name: &str) -> Value {
        self.call("spring.method", self.at("OrderStore", &format!(" {name}(")))
            .await
    }
    async fn sql(&self, jpql: &str, engine: &str) -> Result<String, String> {
        let mut p = self.at("OrderStore", "interface");
        p["jpql"] = json!(jpql);
        p["engine"] = json!(engine);
        let r = self.call("spring.sql", p).await;
        match r["why"].as_str() {
            Some(w) => Err(w.to_owned()),
            None => Ok(r["query"]["sql"].as_str().unwrap().to_owned()),
        }
    }
}

fn column(e: &Value, field: &str) -> String {
    let f = e["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == field);
    f.unwrap_or_else(|| panic!("{field} in {e:#}"))["column"]["name"]
        .as_str()
        .unwrap_or("-")
        .to_owned()
}

#[tokio::test]
async fn an_entity_is_its_table_in_both_languages() {
    for kotlin in [false, true] {
        let s = Shop::new(kotlin).await;
        let e = s.entity("Order").await;
        assert_eq!(e["tables"][0]["name"], "orders");
        let names: Vec<&str> = e["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "id",
                "version",
                "code",
                "placedAt",
                "status",
                "level",
                "customer",
                "items",
                "tags",
                "shipTo",
                "shipTo.street",
                "shipTo.city",
                "notes"
            ],
            "{kotlin}"
        );
        for (f, c) in [
            ("id", "id"),
            ("placedAt", "placed_at"),
            ("customer", "customer_id"),
            ("shipTo.street", "street"),
            ("shipTo.city", "ship_city"),
            ("items", "-"),
        ] {
            assert_eq!(column(&e, f), c, "{f} {kotlin}");
        }
        let of = |n: &str| {
            e["fields"]
                .as_array()
                .unwrap()
                .iter()
                .find(|f| f["name"] == n)
                .unwrap()
                .clone()
        };
        assert_eq!(of("id")["generated"], "sequence");
        assert_eq!(of("code")["generated"], "");
        assert_eq!(of("status")["stored"], "name");
        assert_eq!(of("level")["stored"], "number");
        assert_eq!(of("level")["constants"], json!(["LOW", "HIGH"]));
        assert_eq!(of("code")["length"], 40);
        assert_eq!(of("code")["required"], true);
        assert_eq!(of("customer")["key"], "id");
        assert_eq!(of("items")["mapped"], "order");
        assert!(
            of("items")["to"]["path"]
                .as_str()
                .unwrap()
                .contains("OrderItem")
        );
        assert_eq!(
            e["indexes"],
            json!([{ "columns": ["placed_at", "status"], "unique": false }, { "columns": ["code"], "unique": true }])
        );
        assert_eq!(
            column(&s.entity("Customer").await, "country"),
            "country_code"
        );
        assert_eq!(s.entity("Car").await["tables"].as_array().unwrap().len(), 2);

        let all = s.call("spring.entities", json!({ "root": s.root() })).await;
        assert_eq!(all["entities"].as_array().unwrap().len(), 9, "{all}");
        let marks = s
            .call("spring.marks", s.at("OrderStore", "interface"))
            .await;
        let q = marks["marks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["kind"] == "query")
            .count();
        assert_eq!(q, 10, "{marks}");
    }
}

#[tokio::test]
async fn methods_of_a_repository_say_their_sql() {
    for kotlin in [false, true] {
        let s = Shop::new(kotlin).await;
        for (name, want) in [
            (
                "findByStatusAndCustomerFullNameContainingIgnoreCase",
                "select e.*\nfrom orders e\njoin customer c on c.id = e.customer_id\nwhere e.status = :status and upper(c.full_name) like upper('%' || :name || '%')",
            ),
            (
                "findTop3ByShipToCityOrderByPlacedAtDesc",
                "select e.*\nfrom orders e\nwhere e.ship_city = :city\norder by e.placed_at desc\nlimit 3",
            ),
            (
                "countByLevelIn",
                "select count(e.id)\nfrom orders e\nwhere e.level in (:levels)",
            ),
            (
                "findByItemsProduct",
                "select distinct e.*\nfrom orders e\nleft join order_item m0 on m0.order_id = e.id\nwhere m0.product = :product",
            ),
            ("deleteByCode", "delete from orders\nwhere code = :code"),
            (
                "paid",
                "select o.*\nfrom orders o\njoin customer c on c.id = o.customer_id\nwhere c.country_code = :code and o.status = 'PAID'",
            ),
            (
                "raw",
                "select * from orders where code = :code and placed_at::date = :day",
            ),
            (
                "totals",
                "select c.full_name, count(o.id), max(o.level)\nfrom orders o\njoin customer c on c.id = o.customer_id\nwhere exists (select 1 from order_item i where i.order_id = o.id) and (select count(*) from order_tag o2\njoin tag t on t.id = o2.tag_ref where o2.order_ref = o.id) > 1\ngroup by c.full_name",
            ),
            (
                "raise",
                "update orders\nset level = 1\nwhere customer_id = :who",
            ),
        ] {
            let r = s.method(name).await;
            assert!(r["why"].is_null(), "{name}: {r}");
            assert_eq!(r["query"]["sql"], want, "{name} {kotlin}");
        }
        let p = |r: &Value| r["query"]["params"].clone();
        let r = p(&s
            .method("findByStatusAndCustomerFullNameContainingIgnoreCase")
            .await);
        assert_eq!(r[0]["choices"], json!([["OPEN", "OPEN"], ["PAID", "PAID"]]));
        assert_eq!(r[1]["text"], true);
        let r = p(&s.method("countByLevelIn").await);
        assert_eq!(r[0]["many"], true);
        assert_eq!(r[0]["choices"], json!([["LOW", "0"], ["HIGH", "1"]]));
        assert_eq!(p(&s.method("raise").await)[0]["ty"], "id of Customer");
        assert_eq!(p(&s.method("raw").await).as_array().unwrap().len(), 2);
        let why = s.method("findByColour").await["why"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(why, "`Order` has no property for `Colour` in the name");
    }
}

#[tokio::test]
async fn queries_become_the_sql_of_each_database() {
    let s = Shop::new(false).await;
    let ok = [
        (
            "from Order where customer.fullName = 'a' order by placedAt",
            "postgresql",
            "select o.*\nfrom orders o\njoin customer c on c.id = o.customer_id\nwhere c.full_name = 'a'\norder by o.placed_at",
        ),
        (
            "select o.customer from Order o",
            "postgresql",
            "select c.*\nfrom orders o\njoin customer c on c.id = o.customer_id",
        ),
        (
            "select o.id, o.customer.id, o.shipTo from Order o where o.customer.country.name like 'N%'",
            "postgresql",
            "select o.id, o.customer_id, o.street, o.ship_city\nfrom orders o\njoin customer c on c.id = o.customer_id\njoin country c2 on c2.iso = c.country_code\nwhere c2.name like 'N%'",
        ),
        (
            "select t from Tag t join t.orders o where o.code = :c",
            "postgresql",
            "select t.*\nfrom tag t\njoin order_tag o2 on o2.tag_ref = t.id\njoin orders o on o.id = o2.order_ref\nwhere o.code = :c",
        ),
        (
            "select o from Order o join o.notes n where n = 'x'",
            "postgresql",
            "select o.*\nfrom orders o\njoin order_notes n on n.order_id = o.id\nwhere n.notes = 'x'",
        ),
        (
            "select c from Car c where c.plate = 'x' and c.doors = 4",
            "postgresql",
            "select c.*, v.*\nfrom car c\njoin vehicle v on v.id = c.id\nwhere v.plate = 'x' and c.doors = 4",
        ),
        (
            "select p from CardPayment p where p.cents > 10L or p.last4 is null",
            "postgresql",
            "select p.*\nfrom payment p\nwhere p.dtype = 'CARD' and (p.cents > 10 or p.last4 is null)",
        ),
        (
            "select c from Customer c where c.active = true and exists (select 1 from Order o where o.customer = c)",
            "oracle",
            "select c.*\nfrom customer c\nwhere c.active = 1 and exists (select 1 from orders o where o.customer_id = c.id)",
        ),
        (
            "select count(o) as n, o.status as s from Order o group by o.status having count(o) > 1 order by n desc",
            "mysql",
            "select count(o.id) as n, o.status as s\nfrom orders o\ngroup by o.status\nhaving count(o.id) > 1\norder by n desc",
        ),
        (
            "from Order o where o.status = PAID and o.level = HIGH and o.level <> 'LOW'",
            "postgresql",
            "select o.*\nfrom orders o\nwhere o.status = 'PAID' and o.level = 1 and o.level <> 0",
        ),
        (
            "select concat(c.fullName, '!') from Customer c limit 5",
            "sqlserver",
            "select concat(c.full_name, '!')\nfrom customer c\norder by (select null)\noffset 0 rows fetch next 5 rows only",
        ),
        (
            "select case when o.level = com.shop.Level.HIGH then 'h' else 'l' end from Order o",
            "postgresql",
            "select case when o.level = 1 then 'h' else 'l' end\nfrom orders o",
        ),
        (
            "delete from Order o where o.id in (select i.order.id from OrderItem i where i.amount = 0)",
            "postgresql",
            "delete from orders\nwhere orders.id in (select i.order_id from order_item i where i.amount = 0)",
        ),
    ];
    for (q, engine, want) in ok {
        assert_eq!(s.sql(q, engine).await.as_deref(), Ok(want), "{q}");
    }
    for (q, why) in [
        ("select o from Orders o", "there is no entity `Orders`"),
        (
            "select o from Order o where o.colour = 1",
            "`Order` has no `colour`",
        ),
        (
            "select o from Order o where o.items.product = 'x'",
            "`items` has many: a path cannot go on behind it, only a `join`",
        ),
        (
            "select o from Order o where :t member of o.tags",
            "`member of` is not translated",
        ),
        (
            "update Order o set o.code = 'x' where o.customer.active = false",
            "a change that looks through `customer` is not translated",
        ),
        (
            "select o from Order o where o.code = #{principal.name}",
            "`#{principal.name}` is worked out by Spring only",
        ),
        (
            "select x from (select o from Order o) x",
            "a query in `from` is not translated",
        ),
    ] {
        assert_eq!(s.sql(q, "postgresql").await, Err(why.to_owned()), "{q}");
    }
}

#[tokio::test]
async fn the_naming_strategy_of_the_settings_counts() {
    let s = Shop::new(false).await;
    let res = s.root().join("src/main/resources");
    std::fs::create_dir_all(&res).unwrap();
    std::fs::write(
        res.join("application.yml"),
        "spring:\n  jpa:\n    hibernate:\n      naming:\n        physical-strategy: org.hibernate.boot.model.naming.PhysicalNamingStrategyStandardImpl\n    properties:\n      hibernate:\n        default_schema: sales\n",
    )
    .unwrap();
    let e = s.entity("Order").await;
    assert_eq!(column(&e, "placedAt"), "placedAt");
    assert_eq!(e["schema"]["name"], "sales");
    assert_eq!(
        s.sql(
            "select i.product from OrderItem i where i.amount > 1",
            "postgresql"
        )
        .await
        .unwrap(),
        "select i.product\nfrom sales.OrderItem i\nwhere i.amount > 1"
    );
}

#[tokio::test]
async fn jpql_is_completed_and_checked_while_it_is_written() {
    for kotlin in [false, true] {
        let s = Shop::new(kotlin).await;
        let write = |q: &str| {
            let end = if kotlin {
                "fun a(): List<Order>"
            } else {
                "List<Order> a();"
            };
            let head = if kotlin {
                "interface OrderStore : JpaRepository<Order, Long> {"
            } else {
                "public interface OrderStore extends JpaRepository<Order, Long> {"
            };
            format!(
                "package com.shop{}\nimport org.springframework.data.jpa.repository.*{}\n{head}\n    @Query({q})\n    {end}\n}}\n",
                if kotlin { "" } else { ";" },
                if kotlin { "" } else { ";" },
            )
        };
        for (q, want) in [
            ("\"select o from Order o where o.plac|\"", "placedAt"),
            (
                "\"select o from Order o join o.customer c where c.full|\"",
                "fullName",
            ),
            (
                "\"select o from Order o \" + \"where o.customer.country.na|\"",
                "name",
            ),
            (
                "\"\"\"\n  select o from Order o\n  where o.shipTo.ci|\n\"\"\"",
                "city",
            ),
            ("\"select o from Orde|\"", "Order"),
        ] {
            let text = write(q);
            let at = text.find('|').unwrap();
            let mut p = s.at("OrderStore", "interface");
            p["text"] = json!(text.replace('|', ""));
            p["at"] = json!(at);
            let r = s.call("spring.complete", p).await;
            assert_eq!(r["choices"][0]["label"], want, "{q} {kotlin} {r}");
        }
        for (q, name, why) in [
            (
                "\"select o from Order o where o.colour = 1\"",
                "colour",
                "Order has no colour",
            ),
            (
                "\"select o from Orders o\"",
                "Orders",
                "There is no entity Orders",
            ),
            // Not translated, but no fault.
            (
                "\"select o from Order o where :t member of o.tags\"",
                "",
                "",
            ),
            ("\"select * from nothing\", nativeQuery = true", "", ""),
        ] {
            let text = write(q);
            let mut p = s.at("OrderStore", "interface");
            p["text"] = json!(text);
            let r = s.call("spring.check", p).await;
            let list = r["problems"].as_array().unwrap();
            if why.is_empty() {
                assert!(list.is_empty(), "{q} {kotlin} {r}");
                continue;
            }
            assert_eq!(list.len(), 1, "{q} {kotlin} {r}");
            let (from, to) = (
                list[0]["from"].as_u64().unwrap(),
                list[0]["to"].as_u64().unwrap(),
            );
            assert_eq!(&text[from as usize..to as usize], name);
            assert_eq!(list[0]["message"].as_str().unwrap().replace('`', ""), why);
        }
    }
}
