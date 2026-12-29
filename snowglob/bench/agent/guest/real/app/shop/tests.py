from django.test import TestCase

from .models import Customer, Order


class SummaryTests(TestCase):
    @classmethod
    def setUpTestData(cls):
        c = Customer.objects.create(name="Ada")
        Order.objects.bulk_create(Order(customer=c, cents=100 * i, status="new" if i % 2 else "paid") for i in range(500))

    def test_summary(self):
        rows = self.client.get("/summary").json()["orders"]
        self.assertEqual([(r["status"], r["n"]) for r in rows], [("new", 250), ("paid", 250)])

    def test_top(self):
        self.assertEqual(self.client.get("/top").json()["top"][0]["customer__name"], "Ada")

    def test_empty(self):
        Order.objects.all().delete()
        self.assertEqual(self.client.get("/summary").json(), {"orders": []})
