"""For `manage.py test` and pytest alike."""
from django.db import IntegrityError
from django.test import TestCase

from shop.models import Product, order


class OrderTest(TestCase):
    def test_order(self):
        self.assertEqual(order(10, 3), 7)

    def test_too_much(self):
        with self.assertRaises(IntegrityError):
            order(10, 11)


class SeedTest(TestCase):
    def test_what_migrations_added(self):
        self.assertEqual(Product.objects.count(), 1000)


class UserTest(TestCase):
    def test_other_apps(self):
        from django.contrib.auth.models import User
        self.assertEqual(User.objects.create_user("ada").pk is not None, True)
