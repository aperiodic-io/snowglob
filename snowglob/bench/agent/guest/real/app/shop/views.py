import itertools

from django.db.models import Count, Sum
from django.http import JsonResponse

from .models import Order

hits = itertools.count(1)  # lives in the process only: shows whether a rewind brings memory back


def summary(request):
    rows = Order.objects.values("status").annotate(n=Count("id"), cents=Sum("cents")).order_by("status")
    return JsonResponse({"orders": list(rows)})


def top(request):
    rows = Order.objects.values("customer__name").annotate(cents=Sum("cents")).order_by("-cents", "customer__name")[:5]
    return JsonResponse({"top": list(rows)})


def hit(request):
    return JsonResponse({"hits": next(hits)})


def ready(request):
    return JsonResponse({"ready": True})
