from django.db import models


class Customer(models.Model):
    name = models.CharField(max_length=100)


class Order(models.Model):
    customer = models.ForeignKey(Customer, models.CASCADE)
    cents = models.IntegerField()
    status = models.CharField(max_length=20, db_index=True)
